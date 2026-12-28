//! End-to-end `CameraPreviewTable` + `CameraFrameHub` + `register_camera_skia` verification.
//!
//! On macOS (`skia-metal` dev-dependency), allocates real `IOSurface`s (BGRA8 and bi-planar NV12
//! `kCVPixelFormatType_420YpCbCr8BiPlanarFullRange`) with a 4-quadrant color pattern, renders a
//! rounded-corner `CameraPreviewTable` underneath a translucent NV badge overlay through real
//! Metal Ganesh `GpuSurface`, verifies decoded RGB colors, rounded-corner clipping, overlay
//! compositing, CPU↔Metal parity, and 3-round context-loss recovery with zero leaked leases.

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_camera::{CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FrameColorRange, FrameColorSpace, FramePixelFormat,
    FrameSourceId,
    FrameTransfer, NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Position, Visual};

use nativeview_camera_skia::{register_camera_skia, CameraFrameHub};

const QUAD_TL: (u8, u8, u8) = (230, 35, 35);
const QUAD_TR: (u8, u8, u8) = (35, 215, 45);
const QUAD_BL: (u8, u8, u8) = (35, 65, 230);
const QUAD_BR: (u8, u8, u8) = (240, 240, 240);

fn quadrant_rgb(x: u32, y: u32, w: u32, h: u32) -> (u8, u8, u8) {
    match (x < w / 2, y < h / 2) {
        (true, true) => QUAD_TL,
        (false, true) => QUAD_TR,
        (true, false) => QUAD_BL,
        (false, false) => QUAD_BR,
    }
}

fn rgb_to_rec601_full_yuv(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let (rf, gf, bf) = (f32::from(r), f32::from(g), f32::from(b));
    let y = (0.299 * rf + 0.587 * gf + 0.114 * bf).round().clamp(0.0, 255.0) as u8;
    let cb = (128.0 - 0.168_736 * rf - 0.331_264 * gf + 0.5 * bf)
        .round()
        .clamp(0.0, 255.0) as u8;
    let cr = (128.0 + 0.5 * rf - 0.418_688 * gf - 0.081_312 * bf)
        .round()
        .clamp(0.0, 255.0) as u8;
    (y, cb, cr)
}

fn assert_rgb_close(actual: (u8, u8, u8), expected: (u8, u8, u8), tol: u8, label: &str) {
    let dr = actual.0.abs_diff(expected.0);
    let dg = actual.1.abs_diff(expected.1);
    let db = actual.2.abs_diff(expected.2);
    assert!(
        dr <= tol && dg <= tol && db <= tol,
        "{label}: actual={actual:?} expected={expected:?} (tol={tol})"
    );
}

fn build_camera_preview_scene(session_id: u32) -> (NodeStore, SkiaBackend, Arc<CameraFrameHub>) {
    let mut store = NodeStore::new();
    let mut backend = SkiaBackend::new();
    let hub = Arc::new(CameraFrameHub::new());
    let _handle = register_camera_skia(backend.table_registry_mut(), Arc::clone(&hub));

    let mut tx = store.tx();
    let preview = tx.create();
    let badge = tx.create();
    tx.set_children(NodeId::ROOT, &[preview, badge]);
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    tx.edit::<Layout>(preview)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    tx.edit::<Visual>(preview).border_radius(24.0);
    tx.edit::<CameraPreviewTable>(preview)
        .session_id(nativeview_camera::CameraSessionId(session_id))
        .fit(CameraResizeMode::Fill)
        .mirror(CameraMirrorMode::Auto)
        .orientation_lock(CameraOrientationLock::Auto);

    // Translucent NV badge overlay positioned over the bottom-right quadrant.
    tx.edit::<Layout>(badge)
        .position(Position::Absolute)
        .inset_left(Length::points(100.0))
        .inset_top(Length::points(100.0))
        .width(Length::points(40.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(badge).background(Rgba::new(0, 120, 200, 128));

    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 160.0,
            height: 160.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    (store, backend, hub)
}

#[test]
fn camera_preview_cpu_fallback_renders_nv12_with_rounded_corners_and_overlay() {
    let (store, backend, hub) = build_camera_preview_scene(1);
    let (w, h) = (160u32, 160u32);
    let y_len = (w * h) as usize;
    let uv_h = h / 2;
    let uv_stride = w;
    let mut data = vec![0u8; y_len + (uv_stride * uv_h) as usize];
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = quadrant_rgb(x, y, w, h);
            let (luma, _, _) = rgb_to_rec601_full_yuv(r, g, b);
            data[(y * w + x) as usize] = luma;
        }
    }
    for cy in 0..uv_h {
        for cx in 0..(w / 2) {
            let (r, g, b) = quadrant_rgb(cx * 2, cy * 2, w, h);
            let (_, cb, cr) = rgb_to_rec601_full_yuv(r, g, b);
            let idx = y_len + (cy * uv_stride + cx * 2) as usize;
            data[idx] = cb;
            data[idx + 1] = cr;
        }
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane { offset: 0, stride_bytes: w, pixel_stride: 1, _pad: 0 };
    planes[1] = NvFramePlane { offset: y_len as u32, stride_bytes: uv_stride, pixel_stride: 2, _pad: 0 };
    let lease = ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Nv12,
            color_space: FrameColorSpace::Rec601,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(1),
            timestamp_ns: 1,
            frame_seq: 1,
            planes,
        },
        data.into_boxed_slice(),
    )
    .expect("valid CPU NV12 lease");
    assert!(hub.publish_session(1, lease));

    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::rgb(12, 16, 24), Some((&store, registry)))
        .expect("cpu render");
    assert_eq!(cpu.cache_stats().plugin_entries, 0);

    let mut buf = PixelBuffer::new(160, 160);
    cpu.copy_to_pixel_buffer(&mut buf).expect("cpu readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 4, "CPU Camera TL");
    assert_rgb_close(buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 4, "CPU Camera TR");
    assert_rgb_close(buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 4, "CPU Camera BL");
    assert_rgb_close(buf.get_rgb(150, 150).expect("BR"), QUAD_BR, 4, "CPU Camera BR");
    assert_eq!(buf.get_rgb(2, 2), Some((12, 16, 24)));
    assert_rgb_close(buf.get_rgb(120, 120).expect("overlay"), (120, 180, 220), 6, "CPU Camera overlay");
}

#[test]
fn camera_preview_mirror_modes_resolve_without_xor_bug() {
    for (mode, expected_tl, expected_tr, label) in [
        (CameraMirrorMode::Auto, QUAD_TR, QUAD_TL, "Auto follows frame.is_mirrored()"),
        (CameraMirrorMode::Never, QUAD_TL, QUAD_TR, "Never disables mirroring"),
        (CameraMirrorMode::Always, QUAD_TR, QUAD_TL, "Always forces mirroring without XOR cancel"),
    ] {
        let (mut store, mut backend, hub) = build_camera_preview_scene(11);
        let preview = store.children(NodeId::ROOT)[0];
        let mut tx = store.tx();
        tx.edit::<CameraPreviewTable>(preview).mirror(mode);
        let mut cs = ChangeSet::default();
        tx.commit_into(&mut cs);
        backend.commit(&store, &cs).expect("commit");

        let (w, h) = (64u32, 64u32);
        let mut data = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = quadrant_rgb(x, y, w, h);
                let px = ((y * w + x) * 4) as usize;
                data[px] = b;
                data[px + 1] = g;
                data[px + 2] = r;
                data[px + 3] = 255;
            }
        }
        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        planes[0] = NvFramePlane { offset: 0, stride_bytes: w * 4, pixel_stride: 4, _pad: 0 };
        let lease = ExternalFrameLease::from_cpu_buffer(
            CpuFrameDesc {
                width: w,
                height: h,
                pixel_format: FramePixelFormat::Bgra8,
                color_space: FrameColorSpace::Srgb,
                transfer: FrameTransfer::Srgb,
                color_range: FrameColorRange::Full,
                rotation_deg: 0,
                mirrored: true,
                source_id: FrameSourceId(1),
                timestamp_ns: 1,
                frame_seq: 1,
                planes,
            },
            data.into_boxed_slice(),
        )
        .expect("mirrored BGRA8 lease");
        assert!(hub.publish_session(11, lease));

        let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu surface");
        let (scene, registry) = backend.scene_paint_parts();
        cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
            .expect("render");
        let mut buf = PixelBuffer::new(160, 160);
        cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert_rgb_close(buf.get_rgb(40, 40).expect("TL"), expected_tl, 4, &format!("{label} TL"));
        assert_rgb_close(buf.get_rgb(120, 40).expect("TR"), expected_tr, 4, &format!("{label} TR"));
    }
}

#[cfg(target_os = "macos")]
mod macos_metal_e2e {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::atomic::{fence, AtomicIsize, AtomicUsize, Ordering};
    use std::sync::Arc;

    use nativeview_abi::ColorRgba;
    use nativeview_backend_skia::{
        CpuSkiaSurface, GpuBackendKind, GpuContextLossReason, GpuSurface, GpuSurfaceBackend,
        GpuSurfaceConfig, PixelBuffer,
    };
    use nativeview_resources::external_frame::{
        ExternalFrame, ExternalFrameLease, FrameBackingKind, FrameColorRange, FrameColorSpace,
        FramePixelFormat, FrameTransfer, NvFramePlane, NvMappedPlane,
        NV_FRAME_FLAG_CPU_MAPPABLE, NV_FRAME_FLAG_GPU_BACKED, NV_VIDEO_FRAME_MAX_PLANES,
        NV_VIDEO_FRAME_VERSION,
    };

    use super::{
        assert_rgb_close, build_camera_preview_scene, quadrant_rgb, rgb_to_rec601_full_yuv,
        QUAD_BL, QUAD_BR, QUAD_TL, QUAD_TR,
    };

    const PIX_FMT_32_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
    const PIX_FMT_420F: u32 = u32::from_be_bytes(*b"420f");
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

    struct SurfaceLeaseState {
        surface: *mut c_void,
        plane_count: u32,
        refs: AtomicUsize,
        live_refs: Arc<AtomicIsize>,
    }

    unsafe extern "C" fn retain_surface(ctx: *mut c_void) {
        // SAFETY: `ctx` is a live `SurfaceLeaseState`.
        let st = unsafe { &*(ctx as *const SurfaceLeaseState) };
        st.refs.fetch_add(1, Ordering::Relaxed);
        st.live_refs.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `st.surface` is a live `IOSurfaceRef`.
        unsafe { CFRetain(st.surface.cast()) };
    }

    unsafe extern "C" fn release_surface(ctx: *mut c_void) {
        // SAFETY: `ctx` is a live `SurfaceLeaseState`.
        let st = unsafe { &*(ctx as *const SurfaceLeaseState) };
        st.live_refs.fetch_sub(1, Ordering::AcqRel);
        // SAFETY: paired with `CFRetain`.
        unsafe { CFRelease(st.surface.cast()) };
        if st.refs.fetch_sub(1, Ordering::Release) == 1 {
            fence(Ordering::Acquire);
            // SAFETY: last reference dropped.
            drop(unsafe { Box::from_raw(ctx as *mut SurfaceLeaseState) });
        }
    }

    unsafe extern "C" fn map_surface_cpu(
        ctx: *mut c_void,
        out_planes: *mut NvMappedPlane,
        max_planes: u32,
        out_plane_count: *mut u32,
    ) -> bool {
        if ctx.is_null() || out_planes.is_null() || out_plane_count.is_null() {
            return false;
        }
        // SAFETY: `ctx` is a live `SurfaceLeaseState`.
        let st = unsafe { &*(ctx as *const SurfaceLeaseState) };
        // SAFETY: `st.surface` is a live `IOSurfaceRef`.
        if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 {
            return false;
        }
        let count = st.plane_count.min(max_planes);
        for i in 0..count as usize {
            // SAFETY: `st.surface` is locked read-only.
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
            // SAFETY: `out_planes` has `max_planes >= count`.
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
        // SAFETY: `out_plane_count` is non-null.
        unsafe { *out_plane_count = count };
        true
    }

    unsafe extern "C" fn unmap_surface_cpu(ctx: *mut c_void) {
        if ctx.is_null() {
            return;
        }
        // SAFETY: paired 1-to-1 with `map_surface_cpu`.
        let st = unsafe { &*(ctx as *const SurfaceLeaseState) };
        // SAFETY: `st.surface` is locked read-only.
        unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
    }

    fn make_real_iosurface_lease(
        fmt: FramePixelFormat,
        seq: u64,
        live_refs: Arc<AtomicIsize>,
    ) -> ExternalFrameLease {
        let (w, h) = (160u32, 160u32);
        let cv_fmt = match fmt {
            FramePixelFormat::Bgra8 => PIX_FMT_32_BGRA,
            FramePixelFormat::Nv12 => PIX_FMT_420F,
            _ => unreachable!("BGRA8 or NV12"),
        };
        // SAFETY: CoreFoundation & CoreVideo C FFI creating a real Metal-compatible IOSurface.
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
            CFRetain(surface.cast());
            (pb, surface)
        };

        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        // SAFETY: lock IOSurface, write 4-quadrant BGRA8 or bi-planar NV12 pixels, then unlock.
        unsafe {
            assert_eq!(IOSurfaceLock(iosurface, 0, ptr::null_mut()), 0);
            match fmt {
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
                    for y in 0..h as usize {
                        let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                        for (x, slot) in row.iter_mut().enumerate().take(w as usize) {
                            let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                            let (luma, _, _) = rgb_to_rec601_full_yuv(r, g, b);
                            *slot = luma;
                        }
                    }
                    for cy in 0..(h as usize / 2) {
                        let row = std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                        for cx in 0..(w as usize / 2) {
                            let (r, g, b) = quadrant_rgb((cx * 2) as u32, (cy * 2) as u32, w, h);
                            let (_, cb, cr) = rgb_to_rec601_full_yuv(r, g, b);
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
            CFRelease(pb.cast());
        }

        let plane_count = fmt.plane_count();
        live_refs.fetch_add(1, Ordering::Relaxed);
        let ctx = Box::into_raw(Box::new(SurfaceLeaseState {
            surface: iosurface,
            plane_count: u32::from(plane_count),
            refs: AtomicUsize::new(1),
            live_refs,
        })) as *mut c_void;

        let frame = ExternalFrame {
            version: NV_VIDEO_FRAME_VERSION,
            plane_count,
            pixel_format: fmt as u8,
            color_space: if fmt == FramePixelFormat::Nv12 {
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
            retain_fn: Some(retain_surface),
            release_fn: Some(release_surface),
            map_cpu_fn: Some(map_surface_cpu),
            unmap_cpu_fn: Some(unmap_surface_cpu),
            _reserved_ptr: ptr::null_mut(),
        };
        // SAFETY: `frame` transfers one live retain on `SurfaceLeaseState` + `iosurface`.
        unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid IOSurface lease")
    }

    fn new_metal_surface() -> GpuSurface {
        let s = GpuSurface::new(GpuSurfaceConfig {
            width: 160,
            height: 160,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            ..Default::default()
        })
        .expect("live Metal offscreen GpuSurface");
        assert_eq!(s.kind(), GpuBackendKind::Metal);
        s
    }

    #[test]
    fn camera_preview_metal_iosurface_nv12_bgra8_overlay_parity_and_3_round_loss_recovery() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let clear = ColorRgba::rgb(12, 16, 24);
        let (store, backend, hub) = build_camera_preview_scene(5);
        let (scene, registry) = backend.scene_paint_parts();

        for (seq, fmt, label) in [
            (1u64, FramePixelFormat::Bgra8, "Camera Metal BGRA8"),
            (2u64, FramePixelFormat::Nv12, "Camera Metal NV12"),
        ] {
            let lease = make_real_iosurface_lease(fmt, seq, Arc::clone(&live_refs));
            assert!(hub.publish_session(5, lease));

            let mut gpu = new_metal_surface();
            let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu surface");
            gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                .expect("Metal render");
            cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                .expect("CPU render");

            let mut gpu_buf = PixelBuffer::new(160, 160);
            let mut cpu_buf = PixelBuffer::new(160, 160);
            gpu.copy_to_pixel_buffer(&mut gpu_buf).expect("Metal readback");
            cpu.copy_to_pixel_buffer(&mut cpu_buf).expect("CPU readback");

            assert_rgb_close(gpu_buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 4, &format!("{label} TL"));
            assert_rgb_close(gpu_buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 4, &format!("{label} TR"));
            assert_rgb_close(gpu_buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 4, &format!("{label} BL"));
            assert_rgb_close(gpu_buf.get_rgb(150, 150).expect("BR"), QUAD_BR, 4, &format!("{label} BR"));
            assert_eq!(gpu_buf.get_rgb(2, 2), Some((12, 16, 24)), "{label} rounded corner");
            assert_rgb_close(gpu_buf.get_rgb(120, 120).expect("badge"), (120, 180, 220), 6, &format!("{label} badge"));

            for (x, y) in [(2, 2), (40, 40), (120, 40), (40, 120), (120, 120), (150, 150)] {
                assert_rgb_close(
                    gpu_buf.get_rgb(x, y).expect("gpu"),
                    cpu_buf.get_rgb(x, y).expect("cpu"),
                    4,
                    &format!("{label} parity at ({x},{y})"),
                );
            }

            // 3-round GPU context-loss recovery with exact 0 leaked IOSurface leases.
            let baseline = gpu_buf.pixels().to_vec();
            for round in 1..=3 {
                gpu.evict_and_abandon_for_loss(GpuContextLossReason::DeviceRemoved);
                assert!(gpu.is_context_lost(), "{label} round {round} context lost");
                assert_eq!(
                    live_refs.load(Ordering::Acquire),
                    1,
                    "{label} round {round}: GPU cache eviction must release held IOSurface lease"
                );
                drop(gpu);
                gpu = new_metal_surface();
                gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                    .expect("recovered Metal render");
                let mut rec_buf = PixelBuffer::new(160, 160);
                gpu.copy_to_pixel_buffer(&mut rec_buf).expect("recovered readback");
                assert_eq!(
                    rec_buf.pixels(),
                    baseline.as_slice(),
                    "{label} round {round}: post-recovery pixels must match identically"
                );
            }
            drop(gpu);
            hub.clear();
            assert_eq!(
                live_refs.load(Ordering::Acquire),
                0,
                "{label}: zero leaked IOSurface refs"
            );
        }
    }
}
