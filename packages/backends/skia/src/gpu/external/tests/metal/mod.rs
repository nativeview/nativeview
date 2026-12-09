use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{fence, AtomicIsize, AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_resources::external_frame::{
    ExternalFrame, ExternalFrameLease, ExternalTextureId, FrameBackingKind, FrameColorRange,
    FrameColorSpace, FramePixelFormat, FrameTransfer, NvFramePlane, NvMappedPlane,
    NV_FRAME_FLAG_CPU_MAPPABLE, NV_FRAME_FLAG_GPU_BACKED, NV_VIDEO_FRAME_MAX_PLANES,
    NV_VIDEO_FRAME_VERSION,
};

use super::{
    assert_rgb_close, build_scene_with_ext_node_and_overlay, quadrant_rgb,
    rgb_to_rec601_full_yuv, QUAD_BL, QUAD_BR, QUAD_TL, QUAD_TR,
};
use crate::gpu::metal::MetalSwapchain;
use crate::gpu::{
    CpuSkiaSurface, GpuBackendKind, GpuContextLossReason, GpuSurface, GpuSurfaceBackend,
    GpuSurfaceConfig,
};
use crate::PixelBuffer;

const PIX_FMT_32_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const PIX_FMT_420F: u32 = u32::from_be_bytes(*b"420f");
const PIX_FMT_420V: u32 = u32::from_be_bytes(*b"420v");
const PIX_FMT_X420: u32 = u32::from_be_bytes(*b"x420");
const PIX_FMT_XF20: u32 = u32::from_be_bytes(*b"xf20");
const IOSURFACE_LOCK_READ_ONLY: u32 = 1;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *mut c_void;
    fn CFGetRetainCount(cf: *const c_void) -> isize;
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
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
    fn IOSurfaceGetBaseAddressOfPlane(buffer: *mut c_void, plane: usize) -> *mut u8;
    fn IOSurfaceGetBytesPerRowOfPlane(buffer: *mut c_void, plane: usize) -> usize;
    fn IOSurfaceGetHeightOfPlane(buffer: *mut c_void, plane: usize) -> usize;
}

struct TrackedIosurfaceCtx {
    surface: *mut c_void,
    plane_count: u32,
    refs: AtomicUsize,
    live_counter: Arc<AtomicIsize>,
}

unsafe extern "C" fn iosurface_retain(ctx: *mut c_void) {
    // SAFETY: `ctx` is a live `Box::into_raw` pointer to `TrackedIosurfaceCtx`.
    let st = unsafe { &*(ctx as *const TrackedIosurfaceCtx) };
    st.refs.fetch_add(1, Ordering::Relaxed);
    st.live_counter.fetch_add(1, Ordering::Relaxed);
    // SAFETY: `st.surface` is a live `IOSurfaceRef`.
    unsafe { CFRetain(st.surface.cast()) };
}

unsafe extern "C" fn iosurface_release(ctx: *mut c_void) {
    // SAFETY: `ctx` is a live `Box::into_raw` pointer to `TrackedIosurfaceCtx`.
    let st = unsafe { &*(ctx as *const TrackedIosurfaceCtx) };
    st.live_counter.fetch_sub(1, Ordering::AcqRel);
    // SAFETY: paired with initial `CFRetain` or `iosurface_retain`.
    unsafe { CFRelease(st.surface.cast()) };
    if st.refs.fetch_sub(1, Ordering::Release) == 1 {
        fence(Ordering::Acquire);
        // SAFETY: last ref dropped; reclaim `TrackedIosurfaceCtx`.
        drop(unsafe { Box::from_raw(ctx as *mut TrackedIosurfaceCtx) });
    }
}

unsafe extern "C" fn iosurface_map_cpu(
    ctx: *mut c_void,
    out_planes: *mut NvMappedPlane,
    max_planes: u32,
    out_plane_count: *mut u32,
) -> bool {
    if ctx.is_null() || out_planes.is_null() || out_plane_count.is_null() {
        return false;
    }
    // SAFETY: `ctx` is a live `TrackedIosurfaceCtx`.
    let st = unsafe { &*(ctx as *const TrackedIosurfaceCtx) };
    // SAFETY: `st.surface` is a live `IOSurfaceRef`.
    if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 {
        return false;
    }
    let count = st.plane_count.min(max_planes);
    for i in 0..count as usize {
        // SAFETY: `st.surface` is locked for read.
        let (base, stride, height) = unsafe {
            if st.plane_count == 1 {
                (
                    IOSurfaceGetBaseAddress(st.surface),
                    IOSurfaceGetBytesPerRow(st.surface),
                    IOSurfaceGetHeight(st.surface),
                )
            } else {
                (
                    IOSurfaceGetBaseAddressOfPlane(st.surface, i),
                    IOSurfaceGetBytesPerRowOfPlane(st.surface, i),
                    IOSurfaceGetHeightOfPlane(st.surface, i),
                )
            }
        };
        // SAFETY: caller provides `out_planes` with capacity `max_planes >= count`.
        unsafe {
            *out_planes.add(i) = NvMappedPlane {
                data: base.cast_const(),
                len: stride * height,
                stride_bytes: stride as u32,
                pixel_stride: if st.plane_count == 1 {
                    4
                } else if i == 0 {
                    1
                } else {
                    2
                },
                _pad: 0,
            };
        }
    }
    // SAFETY: caller provides valid `out_plane_count`.
    unsafe { *out_plane_count = count };
    true
}

unsafe extern "C" fn iosurface_unmap_cpu(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: paired 1-to-1 with `iosurface_map_cpu`.
    let st = unsafe { &*(ctx as *const TrackedIosurfaceCtx) };
    // SAFETY: `st.surface` was locked in `iosurface_map_cpu`.
    unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
}

fn create_iosurface_quadrant_lease(
    w: u32,
    h: u32,
    pixel_format: FramePixelFormat,
    seq: u64,
    live_counter: Arc<AtomicIsize>,
) -> ExternalFrameLease {
    let cv_fmt = match pixel_format {
        FramePixelFormat::Bgra8 => PIX_FMT_32_BGRA,
        FramePixelFormat::Nv12 => PIX_FMT_420F,
        _ => unreachable!("only BGRA8 and NV12 supported in Metal IOSurface helper"),
    };
    // SAFETY: CoreFoundation dictionary creation with standard callbacks and CoreVideo keys.
    let (pb, iosurface) = unsafe {
        let empty_dict = CFDictionaryCreate(
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        );
        assert!(!empty_dict.is_null());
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
        assert!(!attrs.is_null());
        let mut pb = ptr::null_mut();
        let status = CVPixelBufferCreate(
            ptr::null(),
            w as usize,
            h as usize,
            cv_fmt,
            attrs.cast_const(),
            &mut pb,
        );
        CFRelease(attrs.cast());
        CFRelease(empty_dict.cast());
        assert_eq!(status, 0, "CVPixelBufferCreate failed: {status}");
        assert!(!pb.is_null());
        let surface = CVPixelBufferGetIOSurface(pb);
        assert!(!surface.is_null(), "CVPixelBuffer must be IOSurface-backed");
        CFRetain(surface.cast());
        (pb, surface)
    };

    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    // SAFETY: lock real `IOSurface` for CPU write, populate quadrant pixels, then unlock.
    unsafe {
        assert_eq!(IOSurfaceLock(iosurface, 0, ptr::null_mut()), 0);
        match pixel_format {
            FramePixelFormat::Bgra8 => {
                let base = IOSurfaceGetBaseAddress(iosurface);
                let stride = IOSurfaceGetBytesPerRow(iosurface);
                assert!(!base.is_null());
                for y in 0..h as usize {
                    let row = std::slice::from_raw_parts_mut(base.add(y * stride), stride);
                    for x in 0..w as usize {
                        let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                        let px = x * 4;
                        row[px] = b;
                        row[px + 1] = g;
                        row[px + 2] = r;
                        row[px + 3] = 255;
                    }
                }
                planes[0] = NvFramePlane {
                    offset: 0,
                    stride_bytes: stride as u32,
                    pixel_stride: 4,
                    _pad: 0,
                };
            }
            FramePixelFormat::Nv12 => {
                let y_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 0);
                let y_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 0);
                let uv_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 1);
                let uv_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 1);
                assert!(!y_base.is_null() && !uv_base.is_null());
                for y in 0..h as usize {
                    let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                    for (x, slot) in row.iter_mut().enumerate().take(w as usize) {
                        let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                        let (luma, _, _) = rgb_to_rec601_full_yuv(r, g, b);
                        *slot = luma;
                    }
                }
                let uv_h = (h as usize).div_ceil(2);
                let uv_w = (w as usize).div_ceil(2);
                for cy in 0..uv_h {
                    let row =
                        std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                    for cx in 0..uv_w {
                        let (r, g, b) = quadrant_rgb((cx * 2) as u32, (cy * 2) as u32, w, h);
                        let (_, cb, cr) = rgb_to_rec601_full_yuv(r, g, b);
                        row[cx * 2] = cb;
                        row[cx * 2 + 1] = cr;
                    }
                }
                planes[0] = NvFramePlane {
                    offset: 0,
                    stride_bytes: y_stride as u32,
                    pixel_stride: 1,
                    _pad: 0,
                };
                planes[1] = NvFramePlane {
                    offset: 0,
                    stride_bytes: uv_stride as u32,
                    pixel_stride: 2,
                    _pad: 0,
                };
            }
            _ => {}
        }
        assert_eq!(IOSurfaceUnlock(iosurface, 0, ptr::null_mut()), 0);
        // Release temporary CVPixelBuffer now that we hold our own retain on `iosurface`.
        CFRelease(pb.cast());
    }

    let plane_count = pixel_format.plane_count();
    live_counter.fetch_add(1, Ordering::Relaxed);
    let ctx = Box::into_raw(Box::new(TrackedIosurfaceCtx {
        surface: iosurface,
        plane_count: u32::from(plane_count),
        refs: AtomicUsize::new(1),
        live_counter,
    })) as *mut c_void;

    let frame = ExternalFrame {
        version: NV_VIDEO_FRAME_VERSION,
        plane_count,
        pixel_format: pixel_format as u8,
        color_space: if pixel_format == FramePixelFormat::Nv12 {
            FrameColorSpace::Rec601 as u8
        } else {
            FrameColorSpace::Srgb as u8
        },
        transfer: FrameTransfer::Srgb as u8,
        color_range: FrameColorRange::Full as u8,
        flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE,
        _pad0: 0,
        width: w,
        height: h,
        rotation_deg: 0,
        _pad1: 0,
        source_id: 1,
        timestamp_ns: seq * 16_666_667,
        frame_seq: seq,
        planes,
        backing_kind: FrameBackingKind::Iosurface as u8,
        _pad2: [0; 3],
        raw_handle: iosurface as usize as u64,
        aux_handle: 0,
        lease_ctx: ctx,
        retain_fn: Some(iosurface_retain),
        release_fn: Some(iosurface_release),
        map_cpu_fn: Some(iosurface_map_cpu),
        unmap_cpu_fn: Some(iosurface_unmap_cpu),
        _reserved_ptr: ptr::null_mut(),
    };
    // SAFETY: `frame` transfers one live retain on `TrackedIosurfaceCtx` + `iosurface`.
    unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid IOSurface lease")
}

fn metal_gpu_surface() -> GpuSurface {
    let surface = GpuSurface::new(GpuSurfaceConfig {
        width: 160,
        height: 160,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    })
    .expect("live Metal offscreen GpuSurface");
    assert_eq!(surface.kind(), GpuBackendKind::Metal);
    surface
}


fn create_cv_pixel_buffer_quadrant_lease(
    w: u32,
    h: u32,
    pixel_format: FramePixelFormat,
    color_space: FrameColorSpace,
    color_range: FrameColorRange,
    seq: u64,
    live_counter: Arc<AtomicIsize>,
) -> ExternalFrameLease {
    let cv_fmt = match (pixel_format, color_range) {
        (FramePixelFormat::Bgra8, _) => PIX_FMT_32_BGRA,
        (FramePixelFormat::Nv12, FrameColorRange::Video) => PIX_FMT_420V,
        (FramePixelFormat::Nv12, _) => PIX_FMT_420F,
        _ => unreachable!("BGRA8 or NV12"),
    };
    // SAFETY: CoreFoundation + CoreVideo allocate a real Metal-compatible CVPixelBuffer.
    let (pb, iosurface) = unsafe {
        let empty_dict = CFDictionaryCreate(
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        );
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
        let mut pb = ptr::null_mut();
        let status = CVPixelBufferCreate(
            ptr::null(),
            w as usize,
            h as usize,
            cv_fmt,
            attrs.cast_const(),
            &mut pb,
        );
        CFRelease(attrs.cast());
        CFRelease(empty_dict.cast());
        assert_eq!(status, 0);
        let surface = CVPixelBufferGetIOSurface(pb);
        assert!(!surface.is_null());
        (pb, surface)
    };

    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    // SAFETY: populate pixels via IOSurface backing of `pb`.
    unsafe {
        assert_eq!(IOSurfaceLock(iosurface, 0, ptr::null_mut()), 0);
        match pixel_format {
            FramePixelFormat::Bgra8 => {
                let base = IOSurfaceGetBaseAddress(iosurface);
                let stride = IOSurfaceGetBytesPerRow(iosurface);
                for y in 0..h as usize {
                    let row = std::slice::from_raw_parts_mut(base.add(y * stride), stride);
                    for x in 0..w as usize {
                        let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                        let px = x * 4;
                        row[px] = b;
                        row[px + 1] = g;
                        row[px + 2] = r;
                        row[px + 3] = 255;
                    }
                }
                planes[0] = NvFramePlane { offset: 0, stride_bytes: stride as u32, pixel_stride: 4, _pad: 0 };
            }
            FramePixelFormat::Nv12 => {
                let y_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 0);
                let y_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 0);
                let uv_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 1);
                let uv_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 1);
                let conv = if color_space == FrameColorSpace::Rec709
                    && color_range == FrameColorRange::Video
                {
                    super::rgb_to_rec709_limited_yuv
                } else {
                    rgb_to_rec601_full_yuv
                };
                for y in 0..h as usize {
                    let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                    for (x, slot) in row.iter_mut().enumerate().take(w as usize) {
                        let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                        *slot = conv(r, g, b).0;
                    }
                }
                for cy in 0..(h as usize).div_ceil(2) {
                    let row = std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                    for cx in 0..(w as usize).div_ceil(2) {
                        let (r, g, b) = quadrant_rgb((cx * 2) as u32, (cy * 2) as u32, w, h);
                        let (_, cb, cr) = conv(r, g, b);
                        row[cx * 2] = cb;
                        row[cx * 2 + 1] = cr;
                    }
                }
                planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride as u32, pixel_stride: 1, _pad: 0 };
                planes[1] = NvFramePlane { offset: 0, stride_bytes: uv_stride as u32, pixel_stride: 2, _pad: 0 };
            }
            _ => {}
        }
        assert_eq!(IOSurfaceUnlock(iosurface, 0, ptr::null_mut()), 0);
    }

    // Reuse TrackedIosurfaceCtx by retaining `pb` via CFRetain/CFRelease on `surface` slot
    // and mapping CPU via `iosurface` (`pb` stays alive via `CFRetain` until release!).
    struct TrackedCvPbCtx {
        pb: *mut c_void,
        surface: *mut c_void,
        plane_count: u32,
        refs: AtomicUsize,
        live_counter: Arc<AtomicIsize>,
    }
    unsafe extern "C" fn cvpb_retain(ctx: *mut c_void) {
        // SAFETY: `ctx` is a live `Box::into_raw` pointer to `TrackedCvPbCtx`.
        let st = unsafe { &*(ctx as *const TrackedCvPbCtx) };
        st.refs.fetch_add(1, Ordering::Relaxed);
        st.live_counter.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `st.pb` is a live `CVPixelBufferRef`.
        unsafe { CFRetain(st.pb.cast()) };
    }
    unsafe extern "C" fn cvpb_release(ctx: *mut c_void) {
        // SAFETY: `ctx` is a live `Box::into_raw` pointer to `TrackedCvPbCtx`.
        let st = unsafe { &*(ctx as *const TrackedCvPbCtx) };
        st.live_counter.fetch_sub(1, Ordering::AcqRel);
        // SAFETY: paired with initial creation or `cvpb_retain`.
        unsafe { CFRelease(st.pb.cast()) };
        if st.refs.fetch_sub(1, Ordering::Release) == 1 {
            fence(Ordering::Acquire);
            // SAFETY: last reference dropped; reclaim `TrackedCvPbCtx`.
            drop(unsafe { Box::from_raw(ctx as *mut TrackedCvPbCtx) });
        }
    }
    unsafe extern "C" fn cvpb_map_cpu(
        ctx: *mut c_void,
        out_planes: *mut NvMappedPlane,
        max_planes: u32,
        out_plane_count: *mut u32,
    ) -> bool {
        // SAFETY: `ctx` is a live `TrackedCvPbCtx`.
        let st = unsafe { &*(ctx as *const TrackedCvPbCtx) };
        // SAFETY: `st.surface` is the backing `IOSurfaceRef` kept alive by `st.pb`.
        if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 {
            return false;
        }
        let count = st.plane_count.min(max_planes);
        for i in 0..count as usize {
            // SAFETY: `st.surface` is locked read-only above.
            let (base, stride, height) = unsafe {
                if st.plane_count == 1 {
                    (
                        IOSurfaceGetBaseAddress(st.surface),
                        IOSurfaceGetBytesPerRow(st.surface),
                        IOSurfaceGetHeight(st.surface),
                    )
                } else {
                    (
                        IOSurfaceGetBaseAddressOfPlane(st.surface, i),
                        IOSurfaceGetBytesPerRowOfPlane(st.surface, i),
                        IOSurfaceGetHeightOfPlane(st.surface, i),
                    )
                }
            };
            // SAFETY: caller provides `out_planes` with capacity `max_planes >= count`.
            unsafe {
                *out_planes.add(i) = NvMappedPlane {
                    data: base.cast_const(),
                    len: stride * height,
                    stride_bytes: stride as u32,
                    pixel_stride: if st.plane_count == 1 { 4 } else if i == 0 { 1 } else { 2 },
                    _pad: 0,
                };
            }
        }
        // SAFETY: caller provides valid writable `out_plane_count`.
        unsafe { *out_plane_count = count };
        true
    }
    unsafe extern "C" fn cvpb_unmap_cpu(ctx: *mut c_void) {
        // SAFETY: `ctx` is a live `TrackedCvPbCtx`.
        let st = unsafe { &*(ctx as *const TrackedCvPbCtx) };
        // SAFETY: paired 1-to-1 with `cvpb_map_cpu`.
        unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
    }

    let plane_count = pixel_format.plane_count();
    live_counter.fetch_add(1, Ordering::Relaxed);
    let ctx = Box::into_raw(Box::new(TrackedCvPbCtx {
        pb,
        surface: iosurface,
        plane_count: u32::from(plane_count),
        refs: AtomicUsize::new(1),
        live_counter,
    })) as *mut c_void;

    let frame = ExternalFrame {
        version: NV_VIDEO_FRAME_VERSION,
        plane_count,
        pixel_format: pixel_format as u8,
        color_space: color_space as u8,
        transfer: FrameTransfer::Srgb as u8,
        color_range: color_range as u8,
        flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE,
        _pad0: 0,
        width: w,
        height: h,
        rotation_deg: 0,
        _pad1: 0,
        source_id: 1,
        timestamp_ns: seq * 16_666_667,
        frame_seq: seq,
        planes,
        backing_kind: FrameBackingKind::CvPixelBuffer as u8,
        _pad2: [0; 3],
        raw_handle: pb as usize as u64,
        aux_handle: 0,
        lease_ctx: ctx,
        retain_fn: Some(cvpb_retain),
        release_fn: Some(cvpb_release),
        map_cpu_fn: Some(cvpb_map_cpu),
        unmap_cpu_fn: Some(cvpb_unmap_cpu),
        _reserved_ptr: ptr::null_mut(),
    };
    // SAFETY: `frame` transfers one live retain on `TrackedCvPbCtx` + `CVPixelBufferRef`.
    unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid CVPixelBuffer lease")
}


mod cvpb_and_ring;
mod hdr_and_mipmap;
mod iosurface;
