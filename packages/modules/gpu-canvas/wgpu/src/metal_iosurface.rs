//! Zero-copy Apple (macOS & iOS) Metal `IOSurface` render target bridging `wgpu` -> Skia Metal
//! (`nativeview-backend-skia`'s built-in `CVMetalTextureCache` external-texture importer) and
//! native AppKit/UIKit `CALayer.contents` compositors.
//!
//! Pipeline (zero CPU readback on live Metal windows):
//! 1. Allocate an `IOSurface`-backed `BGRA8` buffer via `CVPixelBufferCreate`.
//! 2. Create a Metal `MTLTexture` directly on that `IOSurface` via `wgpu`'s own `MTLDevice`.
//! 3. Wrap the `MTLTexture` into a `wgpu::Texture` via `Device::create_texture_from_hal`.
//! 4. `GpuCanvasRenderer` renders straight into the `IOSurface` on the Metal GPU.
//! 5. Publish an [`ExternalFrameLease`] (`FrameBackingKind::Iosurface`, `FramePixelFormat::Bgra8`)
//!    with `IOSurfaceLock`-based `map_cpu_fn` so live Metal windows import zero-copy via
//!    `CVMetalTextureCache` AND headless CPU screenshots read straight from unified memory.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{fence, AtomicUsize, Ordering};

use nativeview_abi::external_frame::{
    NvFramePlane, NvMappedPlane, NV_FRAME_FLAG_CPU_MAPPABLE, NV_FRAME_FLAG_GPU_BACKED,
    NV_VIDEO_FRAME_MAX_PLANES, NV_VIDEO_FRAME_VERSION,
};
use nativeview_resources::external_frame::{
    ExternalFrame, ExternalFrameLease, FrameBackingKind, FrameColorRange, FrameColorSpace,
    FramePixelFormat, FrameTransfer,
};
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
};

const PIX_FMT_32_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const IOSURFACE_LOCK_READ_ONLY: u32 = 0x0000_0001;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const u8,
        value_callbacks: *const u8,
    ) -> *mut c_void;
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    #[cfg(test)]
    fn CFGetRetainCount(cf: *const c_void) -> isize;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferIOSurfacePropertiesKey: *const c_void;
    static kCVPixelBufferMetalCompatibilityKey: *const c_void;
    fn CVPixelBufferCreate(
        allocator: *const c_void,
        width: usize,
        height: usize,
        pixel_format_type: u32,
        pixel_buffer_attributes: *const c_void,
        pixel_buffer_out: *mut *mut c_void,
    ) -> i32;
    fn CVPixelBufferGetIOSurface(pixel_buffer: *mut c_void) -> *mut c_void;
}

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    fn IOSurfaceLock(buffer: *mut c_void, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceUnlock(buffer: *mut c_void, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceGetBaseAddress(buffer: *mut c_void) -> *mut u8;
    fn IOSurfaceGetBytesPerRow(buffer: *mut c_void) -> usize;
    fn IOSurfaceGetHeight(buffer: *mut c_void) -> usize;
    fn IOSurfaceGetID(buffer: *mut c_void) -> u32;
    fn IOSurfaceIsInUse(buffer: *mut c_void) -> u8;
    #[cfg(test)]
    fn IOSurfaceIncrementUseCount(buffer: *mut c_void);
    #[cfg(test)]
    fn IOSurfaceDecrementUseCount(buffer: *mut c_void);
}

struct IoSurfaceLeaseCtx {
    surface: *mut c_void,
    refs: AtomicUsize,
}

unsafe extern "C" fn iosurface_retain(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is a live `Box::into_raw(Box<IoSurfaceLeaseCtx>)` owned by active leases.
    let st = unsafe { &*(ctx as *const IoSurfaceLeaseCtx) };
    if st.refs.fetch_add(1, Ordering::Relaxed) > isize::MAX as usize {
        std::process::abort();
    }
    // SAFETY: `st.surface` is a live `IOSurfaceRef`.
    unsafe { CFRetain(st.surface.cast()) };
}

unsafe extern "C" fn iosurface_release(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is a live `Box::into_raw(Box<IoSurfaceLeaseCtx>)`.
    let st = unsafe { &*(ctx as *const IoSurfaceLeaseCtx) };
    // SAFETY: paired 1-to-1 with initial `CFRetain` or `iosurface_retain`.
    unsafe { CFRelease(st.surface.cast()) };
    if st.refs.fetch_sub(1, Ordering::Release) == 1 {
        fence(Ordering::Acquire);
        // SAFETY: last ref dropped; reclaim `IoSurfaceLeaseCtx`.
        drop(unsafe { Box::from_raw(ctx as *mut IoSurfaceLeaseCtx) });
    }
}

unsafe extern "C" fn iosurface_map_cpu(
    ctx: *mut c_void,
    out_planes: *mut NvMappedPlane,
    max_planes: u32,
    out_plane_count: *mut u32,
) -> bool {
    if ctx.is_null() || out_planes.is_null() || out_plane_count.is_null() || max_planes == 0 {
        return false;
    }
    // SAFETY: `ctx` is a live `IoSurfaceLeaseCtx`.
    let st = unsafe { &*(ctx as *const IoSurfaceLeaseCtx) };
    // SAFETY: `st.surface` is a live `IOSurfaceRef`.
    if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 {
        return false;
    }
    // SAFETY: `st.surface` is locked read-only; base address/stride/height remain valid until unlock.
    let (base, stride, height) = unsafe {
        (
            IOSurfaceGetBaseAddress(st.surface),
            IOSurfaceGetBytesPerRow(st.surface),
            IOSurfaceGetHeight(st.surface),
        )
    };
    if base.is_null() || stride == 0 || height == 0 {
        // SAFETY: undo lock on unexpected empty surface.
        unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
        return false;
    }
    let (Some(len), Ok(stride_u32)) = (stride.checked_mul(height), u32::try_from(stride)) else {
        // SAFETY: undo lock on overflow.
        unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
        return false;
    };
    // SAFETY: caller provides `out_planes` with capacity >= 1 and valid `out_plane_count`.
    unsafe {
        *out_planes = NvMappedPlane {
            data: base.cast_const(),
            len,
            stride_bytes: stride_u32,
            pixel_stride: 4,
            _pad: 0,
        };
        *out_plane_count = 1;
    }
    true
}

unsafe extern "C" fn iosurface_unmap_cpu(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is a live `IoSurfaceLeaseCtx` locked by `iosurface_map_cpu`.
    let st = unsafe { &*(ctx as *const IoSurfaceLeaseCtx) };
    // SAFETY: paired 1-to-1 with `IOSurfaceLock` in `iosurface_map_cpu`.
    unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
}

/// RAII owner for a retained CoreFoundation `IOSurfaceRef`.
/// Stored as the last field of [`MetalIoSurfaceTarget`] so `wgpu::TextureView` and
/// `wgpu::Texture` are strictly dropped BEFORE `CFRelease` runs.
struct OwnedIoSurface(*mut c_void);

impl OwnedIoSurface {
    #[inline]
    fn as_ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for OwnedIoSurface {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: paired with initial `CFRetain` in `MetalIoSurfaceTarget::try_new`.
            unsafe { CFRelease(self.0.cast()) };
            self.0 = ptr::null_mut();
        }
    }
}

/// Zero-copy `IOSurface`-backed `wgpu::Texture` (`BGRA8Unorm`) shareable directly with Skia Metal.
pub struct MetalIoSurfaceTarget {
    // Field drop order is strictly declaration order: `view` -> `_texture` -> `iosurface`.
    view: wgpu::TextureView,
    _texture: wgpu::Texture,
    width: u32,
    height: u32,
    stride_bytes: u32,
    iosurface: OwnedIoSurface,
}

// SAFETY: `IOSurfaceRef` is ref-counted and thread-safe for CoreFoundation retain/release;
// `wgpu::Texture` and `wgpu::TextureView` are `Send + Sync`.
unsafe impl Send for MetalIoSurfaceTarget {}
// SAFETY: `IOSurfaceRef` refcount operations and `wgpu::Texture`/`TextureView` are thread-safe.
unsafe impl Sync for MetalIoSurfaceTarget {}

impl MetalIoSurfaceTarget {
    /// Allocates an `IOSurface`-backed `BGRA8Unorm` `wgpu::Texture` on `device`'s Metal device.
    ///
    /// Returns `None` if `device` is not backed by Metal or allocation fails.
    pub fn try_new(device: &wgpu::Device, width: u32, height: u32) -> Option<Self> {
        let w = width.max(1);
        let h = height.max(1);
        let min_row_bytes = w.checked_mul(4)?;
        let _total_bytes = (min_row_bytes as usize).checked_mul(h as usize)?;

        // SAFETY: Obtain wgpu's underlying `MTLDevice`; fails cleanly with `None` if non-Metal.
        let mtl_device = unsafe { device.as_hal::<wgpu::hal::api::Metal>() }
            .map(|hal_dev| hal_dev.raw_device().clone())?;

        // SAFETY: Create an IOSurface-backed BGRA8 CVPixelBuffer, retain its IOSurfaceRef, and
        // release the temporary CVPixelBuffer + CFDictionaries.
        let (iosurface, stride_bytes) = unsafe {
            let empty_dict = CFDictionaryCreate(
                ptr::null(),
                ptr::null(),
                ptr::null(),
                0,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            if empty_dict.is_null() {
                return None;
            }
            let keys = [
                kCVPixelBufferIOSurfacePropertiesKey,
                kCVPixelBufferMetalCompatibilityKey,
            ];
            let vals = [empty_dict.cast_const(), kCFBooleanTrue];
            let attrs = CFDictionaryCreate(
                ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                2,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            if attrs.is_null() {
                CFRelease(empty_dict.cast());
                return None;
            }
            let mut pb = ptr::null_mut();
            let status = CVPixelBufferCreate(
                ptr::null(),
                w as usize,
                h as usize,
                PIX_FMT_32_BGRA,
                attrs.cast_const(),
                &mut pb,
            );
            CFRelease(attrs.cast());
            CFRelease(empty_dict.cast());
            if status != 0 || pb.is_null() {
                return None;
            }
            let surface = CVPixelBufferGetIOSurface(pb);
            if surface.is_null() {
                CFRelease(pb.cast());
                return None;
            }
            CFRetain(surface.cast());
            let stride_raw = IOSurfaceGetBytesPerRow(surface);
            CFRelease(pb.cast());
            let Ok(stride) = u32::try_from(stride_raw) else {
                CFRelease(surface.cast());
                return None;
            };
            if stride < min_row_bytes || stride_raw.checked_mul(h as usize).is_none() {
                CFRelease(surface.cast());
                return None;
            }
            (OwnedIoSurface(surface), stride)
        };

        // SAFETY: Construct a 2D BGRA8Unorm MTLTexture directly backed by `iosurface` on plane 0.
        let mtl_tex = unsafe {
            let desc = MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat::BGRA8Unorm,
                w as usize,
                h as usize,
                false,
            );
            desc.setUsage(MTLTextureUsage::RenderTarget.union(MTLTextureUsage::ShaderRead));
            let iosurface_ref: &IOSurfaceRef = &*(iosurface.as_ptr() as *const IOSurfaceRef);
            mtl_device.newTextureWithDescriptor_iosurface_plane(&desc, iosurface_ref, 0)
        }?;

        let extent = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let wgpu_desc = wgpu::TextureDescriptor {
            label: Some("nv_gpu_canvas_iosurface"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        };
        // SAFETY: `mtl_tex` was created on `device`'s `MTLDevice` with exact matching format,
        // dimensions, and RenderTarget|ShaderRead usage.
        let texture = unsafe {
            let hal_tex = wgpu::hal::metal::Device::texture_from_raw(
                mtl_tex,
                wgpu::TextureFormat::Bgra8Unorm,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent::from(extent),
                None,
            );
            device.create_texture_from_hal::<wgpu::hal::api::Metal>(
                hal_tex,
                &wgpu_desc,
                wgpu::TextureUses::COLOR_TARGET,
                true,
            )
        };
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Some(Self {
            view,
            _texture: texture,
            width: w,
            height: h,
            stride_bytes,
            iosurface,
        })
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

    /// Returns the `wgpu::TextureView` to attach as a render-pass color target.
    #[must_use]
    #[inline]
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Returns the system-wide `IOSurfaceID` (`IOSurfaceGetID`) identifying this backing surface.
    #[must_use]
    #[inline]
    pub fn iosurface_id(&self) -> u32 {
        // SAFETY: `self.iosurface` is a live retained `IOSurfaceRef` for `&self`.
        unsafe { IOSurfaceGetID(self.iosurface.as_ptr()) }
    }

    /// Returns `true` if WindowServer or another consumer currently holds an active use count on
    /// this `IOSurface` (`IOSurfaceIsInUse`).
    #[must_use]
    #[inline]
    pub fn is_in_use(&self) -> bool {
        // SAFETY: `self.iosurface` is a live retained `IOSurfaceRef` for `&self`.
        unsafe { IOSurfaceIsInUse(self.iosurface.as_ptr()) != 0 }
    }

    #[cfg(test)]
    pub(crate) fn retain_count(&self) -> isize {
        // SAFETY: `self.iosurface` is a live retained `IOSurfaceRef` for `&self`.
        unsafe { CFGetRetainCount(self.iosurface.as_ptr().cast()) }
    }

    #[cfg(test)]
    pub(crate) fn increment_use_count(&self) {
        // SAFETY: `self.iosurface` is a live retained `IOSurfaceRef` for `&self`.
        unsafe { IOSurfaceIncrementUseCount(self.iosurface.as_ptr()) };
    }

    #[cfg(test)]
    pub(crate) fn decrement_use_count(&self) {
        // SAFETY: paired with `increment_use_count` on live `IOSurfaceRef`.
        unsafe { IOSurfaceDecrementUseCount(self.iosurface.as_ptr()) };
    }

    fn build_frame_descriptor(
        &self,
        surface_id: u32,
        frame_seq: u64,
        lease_ctx: *mut c_void,
    ) -> ExternalFrame {
        let surf_ptr = self.iosurface.as_ptr();
        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        planes[0] = NvFramePlane {
            offset: 0,
            stride_bytes: self.stride_bytes,
            pixel_stride: 4,
            _pad: 0,
        };
        ExternalFrame {
            version: NV_VIDEO_FRAME_VERSION,
            plane_count: 1,
            pixel_format: FramePixelFormat::Bgra8 as u8,
            color_space: FrameColorSpace::Srgb as u8,
            transfer: FrameTransfer::Srgb as u8,
            color_range: FrameColorRange::Full as u8,
            flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE,
            _pad0: 0,
            width: self.width,
            height: self.height,
            rotation_deg: 0,
            _pad1: 0,
            source_id: surface_id,
            timestamp_ns: frame_seq.saturating_mul(16_666_667),
            frame_seq,
            planes,
            backing_kind: FrameBackingKind::Iosurface as u8,
            _pad2: [0; 3],
            raw_handle: surf_ptr as usize as u64,
            aux_handle: u64::from(self.iosurface_id()),
            lease_ctx,
            retain_fn: Some(iosurface_retain),
            release_fn: Some(iosurface_release),
            map_cpu_fn: Some(iosurface_map_cpu),
            unmap_cpu_fn: Some(iosurface_unmap_cpu),
            _reserved_ptr: ptr::null_mut(),
        }
    }

    /// Creates a retained zero-copy [`ExternalFrameLease`] pointing at this `IOSurface`.
    ///
    /// Validates the frame descriptor **before** calling `CFRetain` or allocating
    /// `IoSurfaceLeaseCtx`, so invalid descriptors perform zero allocations and never touch
    /// `IOSurface` refcounts or depend on `from_raw_owned`'s `Err`-path release side effect.
    pub fn to_external_frame_lease(
        &self,
        surface_id: u32,
        frame_seq: u64,
    ) -> Result<ExternalFrameLease, String> {
        let mut frame = self.build_frame_descriptor(surface_id, frame_seq, ptr::null_mut());
        frame
            .validate()
            .map_err(|e| format!("ExternalFrame::validate(IOSurface) failed: {e:?}"))?;

        let surf_ptr = self.iosurface.as_ptr();
        // SAFETY: `self.iosurface` is a live `IOSurfaceRef`; descriptor already validated above,
        // so retaining once and transferring ownership to `from_raw_owned` cannot fail.
        unsafe { CFRetain(surf_ptr.cast()) };
        frame.lease_ctx = Box::into_raw(Box::new(IoSurfaceLeaseCtx {
            surface: surf_ptr,
            refs: AtomicUsize::new(1),
        })) as *mut c_void;

        // SAFETY: `frame` transfers one live retain on `IoSurfaceLeaseCtx` + `self.iosurface`,
        // `version == NV_VIDEO_FRAME_VERSION`, and both `retain_fn` and `release_fn` are symmetric
        // and thread-safe; `from_raw_owned` invokes `release_fn` if validation ever fails.
        unsafe { ExternalFrameLease::from_raw_owned(frame) }
            .map_err(|e| format!("ExternalFrameLease::from_raw_owned(IOSurface) failed: {e:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn try_create_metal_device() -> Option<wgpu::Device> {
        let instance = wgpu::Instance::default();
        let adapter = futures_lite::future::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            },
        ))
        .ok()?;
        let (device, _queue) = futures_lite::future::block_on(
            adapter.request_device(&wgpu::DeviceDescriptor::default()),
        )
        .ok()?;
        Some(device)
    }

    #[test]
    fn metal_iosurface_target_round_trips_lease_cpu_map_and_err_release() {
        let Some(device) = try_create_metal_device() else {
            return;
        };
        let Some(target) = MetalIoSurfaceTarget::try_new(&device, 64, 32) else {
            return;
        };
        assert_eq!(target.width(), 64);
        assert_eq!(target.height(), 32);

        // SAFETY: `target.iosurface` is live for the duration of this test.
        let rc_before = unsafe { CFGetRetainCount(target.iosurface.as_ptr().cast()) };

        // 1. Valid lease retains, maps CPU BGRA8 bytes cleanly, and releases on drop.
        {
            let lease = target
                .to_external_frame_lease(9, 1)
                .expect("valid IOSurface lease");
            assert_eq!(lease.frame().width, 64);
            assert_eq!(lease.frame().height, 32);
            // SAFETY: `target.iosurface` is live.
            let rc_during = unsafe { CFGetRetainCount(target.iosurface.as_ptr().cast()) };
            assert!(rc_during > rc_before);

            let mapped = lease.map_cpu().expect("IOSurfaceLock CPU mapping");
            assert_eq!(mapped.plane_count(), 1);
            let stride = mapped.plane_stride(0).expect("plane 0 stride");
            assert!(stride >= 64 * 4);
            let plane0 = mapped.plane(0).expect("plane 0 bytes");
            assert!(plane0.len() >= (stride as usize) * 32);
        }
        // SAFETY: `target.iosurface` is live.
        let rc_after_valid = unsafe { CFGetRetainCount(target.iosurface.as_ptr().cast()) };
        assert_eq!(rc_after_valid, rc_before);

        // 2. Validation error inside `from_raw_owned` releases `IoSurfaceLeaseCtx` + IOSurface once.
        let surf_ptr = target.iosurface.as_ptr();
        // SAFETY: `target.iosurface` is live; retain once to transfer into `bad_frame`.
        unsafe { CFRetain(surf_ptr.cast()) };
        let ctx = Box::into_raw(Box::new(IoSurfaceLeaseCtx {
            surface: surf_ptr,
            refs: AtomicUsize::new(1),
        })) as *mut c_void;
        let mut bad_frame = target.build_frame_descriptor(9, 2, ctx);
        bad_frame.rotation_deg = 45;
        // SAFETY: `bad_frame` transfers one live retain with symmetric callbacks & valid version.
        let err = unsafe { ExternalFrameLease::from_raw_owned(bad_frame) };
        assert!(err.is_err());
        // SAFETY: `target.iosurface` is live.
        let rc_after_err = unsafe { CFGetRetainCount(target.iosurface.as_ptr().cast()) };
        assert_eq!(
            rc_after_err, rc_before,
            "validation failure must release IOSurface retain exactly once"
        );
    }
}
