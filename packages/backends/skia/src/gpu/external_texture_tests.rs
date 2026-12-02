//! CPU and live macOS Metal (`IOSurface` BGRA8 + bi-planar NV12) verification tests for the
//! generic external-texture seam, rounded-corner clipping, translucent overlay compositing,
//! CPU↔Metal pixel parity, and 3-round GPU context-loss recovery with zero leaked frame leases.

use std::sync::Arc;

use nve_abi::{ColorRgba, SurfaceId};
use nve_engine::{LayoutRect, StoreBackend, Viewport};
use nve_resources::external_frame::{
    CpuFrameDesc, ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalTextureId,
    FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer, NveFramePlane,
    NVE_VIDEO_FRAME_MAX_PLANES,
};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, NveTable, Rgba, TableSlot};
use nve_tables::tables::{ImageFit, Layout, Position, Visual};

use super::{CpuSkiaSurface, GpuSurfaceBackend};
use crate::{ExternalTextureBinding, PixelBuffer, PluginCanvas, SkiaBackend, SkiaTableSystem};

#[allow(dead_code)]
#[derive(NveTable)]
#[nve_table(name = "nve.test.ext_surface", storage = "sparse", flags = "publish")]
struct TestExtSurface {
    #[effect(realize, paint)]
    #[default(0u32)]
    stream_id: u32,
    #[effect(paint)]
    #[default(0u8)]
    fit_code: u8,
    #[effect(paint)]
    #[default(false)]
    mirror_x: bool,
    #[effect(paint)]
    #[default(0u8)]
    quarter_turns: u8,
}

struct TestExtSystem;

impl SkiaTableSystem for TestExtSystem {
    fn slot(&self) -> TableSlot {
        TestExtSurface::slot()
    }

    fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
        false
    }

    fn external_texture(&self, store: &NodeStore, node: NodeId) -> Option<ExternalTextureBinding> {
        let row = store.try_row::<TestExtSurface>(node)?;
        let id = u64::from(row.stream_id());
        if id == 0 {
            return None;
        }
        let fit = match row.fit_code() {
            1 => ImageFit::Contain,
            2 => ImageFit::Fill,
            _ => ImageFit::Cover,
        };
        Some(ExternalTextureBinding {
            texture_id: ExternalTextureId::new(id),
            fit,
            mirror_x: row.mirror_x(),
            quarter_turns: row.quarter_turns(),
        })
    }
}

/// Known 4-quadrant RGB colors (TL=Red, TR=Green, BL=Blue, BR=White).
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

/// Converts RGB `(r, g, b)` to Rec.601 full-range (JPEG) Y, Cb, Cr matching `YUVColorSpace::JPEG_Full`.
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

fn make_cpu_nv12_quadrant_frame(w: u32, h: u32, seq: u64) -> ExternalFrameLease {
    let y_stride = w;
    let uv_stride = w.div_ceil(2) * 2;
    let y_len = (y_stride * h) as usize;
    let uv_h = h.div_ceil(2);
    let uv_len = (uv_stride * uv_h) as usize;
    let mut data = vec![0u8; y_len + uv_len];
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = quadrant_rgb(x, y, w, h);
            let (luma, _, _) = rgb_to_rec601_full_yuv(r, g, b);
            data[(y * y_stride + x) as usize] = luma;
        }
    }
    for cy in 0..uv_h {
        for cx in 0..w.div_ceil(2) {
            let (r, g, b) = quadrant_rgb(cx * 2, cy * 2, w, h);
            let (_, cb, cr) = rgb_to_rec601_full_yuv(r, g, b);
            let idx = y_len + (cy * uv_stride + cx * 2) as usize;
            data[idx] = cb;
            data[idx + 1] = cr;
        }
    }
    let mut planes = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NveFramePlane {
        offset: 0,
        stride_bytes: y_stride,
        pixel_stride: 1,
        _pad: 0,
    };
    planes[1] = NveFramePlane {
        offset: y_len as u32,
        stride_bytes: uv_stride,
        pixel_stride: 2,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Nv12,
            color_space: FrameColorSpace::Rec601,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
            mirrored: false,
            source_id: 1,
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        data.into_boxed_slice(),
    )
    .expect("valid CPU NV12 lease")
}

fn build_scene_with_ext_node_and_overlay(
    stream_id: u32,
    fit_code: u8,
    mirror_x: bool,
    quarter_turns: u8,
    border_radius: f32,
) -> (NodeStore, SkiaBackend, Arc<ExternalFrameHub>) {
    let mut store = NodeStore::new();
    let mut backend = SkiaBackend::new();
    let hub = Arc::new(ExternalFrameHub::new());
    backend.register_table_system(TestExtSystem);
    backend.register_external_frame_source(Arc::clone(&hub) as Arc<dyn ExternalFrameSource>);

    let mut tx = store.tx();
    let preview = tx.create();
    let overlay = tx.create();
    tx.set_children(NodeId::ROOT, &[preview, overlay]);
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    tx.edit::<Layout>(preview)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    tx.edit::<Visual>(preview).border_radius(border_radius);
    tx.edit::<TestExtSurface>(preview)
        .stream_id(stream_id)
        .fit_code(fit_code)
        .mirror_x(mirror_x)
        .quarter_turns(quarter_turns);

    // Translucent dark-cyan badge composited above the bottom-right quadrant (white background).
    tx.edit::<Layout>(overlay)
        .position(Position::Absolute)
        .inset_left(Length::points(100.0))
        .inset_top(Length::points(100.0))
        .width(Length::points(40.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(overlay).background(Rgba::new(0, 120, 200, 128));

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
fn external_texture_cpu_nv12_rotation_mirror_clip_overlay_and_bypasses_picture_cache() {
    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(7, 2, false, 0, 24.0);
    hub.publish(
        ExternalTextureId::new(7),
        make_cpu_nv12_quadrant_frame(160, 160, 1),
    );

    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(
        scene,
        1.0,
        ColorRgba::rgb(12, 16, 24),
        Some((&store, registry)),
    )
    .expect("cpu render");

    // External textures MUST bypass PluginPictureCache completely.
    let stats = cpu.cache_stats();
    assert_eq!(stats.plugin_entries, 0, "must not enter PluginPictureCache");
    assert_eq!(stats.plugin_recordings, 0, "must not record a plugin picture");

    let mut buf = PixelBuffer::new(160, 160);
    cpu.copy_to_pixel_buffer(&mut buf).expect("cpu readback");

    // 4 quadrants decoded cleanly from NV12.
    assert_rgb_close(buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 4, "CPU NV12 TL");
    assert_rgb_close(buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 4, "CPU NV12 TR");
    assert_rgb_close(buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 4, "CPU NV12 BL");
    assert_rgb_close(buf.get_rgb(150, 150).expect("BR outside overlay"), QUAD_BR, 4, "CPU NV12 BR");

    // Rounded corner outside radius (2, 2) must show clear background, not quadrant Red.
    assert_eq!(buf.get_rgb(2, 2), Some((12, 16, 24)), "rounded corner clip");

    // Translucent overlay at (120, 120) composites rgba(0, 120, 200, 128) over QUAD_BR (~240, 240, 240).
    let ov = buf.get_rgb(120, 120).expect("overlay pixel");
    assert_rgb_close(ov, (120, 180, 220), 6, "translucent overlay over NV12");

    // Verify horizontal mirror flips TL <-> TR.
    let (store_m, backend_m, hub_m) = build_scene_with_ext_node_and_overlay(8, 2, true, 0, 0.0);
    hub_m.publish(
        ExternalTextureId::new(8),
        make_cpu_nv12_quadrant_frame(160, 160, 1),
    );
    let mut cpu_m = CpuSkiaSurface::new(160, 160).expect("cpu mirror");
    let (scene_m, reg_m) = backend_m.scene_paint_parts();
    cpu_m
        .render_scene_cached_with_plugins(scene_m, 1.0, ColorRgba::BLACK, Some((&store_m, reg_m)))
        .expect("cpu mirror render");
    let mut buf_m = PixelBuffer::new(160, 160);
    cpu_m.copy_to_pixel_buffer(&mut buf_m).expect("readback");
    assert_rgb_close(buf_m.get_rgb(40, 40).expect("mirrored TL"), QUAD_TR, 4, "mirrored TL=TR");
    assert_rgb_close(buf_m.get_rgb(120, 40).expect("mirrored TR"), QUAD_TL, 4, "mirrored TR=TL");

    // Verify 90° CW quarter turn rotates TL(Red) -> TR and BL(Blue) -> TL.
    let (store_r, backend_r, hub_r) = build_scene_with_ext_node_and_overlay(9, 2, false, 1, 0.0);
    hub_r.publish(
        ExternalTextureId::new(9),
        make_cpu_nv12_quadrant_frame(160, 160, 1),
    );
    let mut cpu_r = CpuSkiaSurface::new(160, 160).expect("cpu rot");
    let (scene_r, reg_r) = backend_r.scene_paint_parts();
    cpu_r
        .render_scene_cached_with_plugins(scene_r, 1.0, ColorRgba::BLACK, Some((&store_r, reg_r)))
        .expect("cpu rot render");
    let mut buf_r = PixelBuffer::new(160, 160);
    cpu_r.copy_to_pixel_buffer(&mut buf_r).expect("readback");
    assert_rgb_close(buf_r.get_rgb(120, 40).expect("rot90 TR"), QUAD_TL, 4, "rot90 TL->TR");
    assert_rgb_close(buf_r.get_rgb(40, 40).expect("rot90 TL"), QUAD_BL, 4, "rot90 BL->TL");

    // Avoid unused warning on LayoutRect import when metal feature is off.
    let _ = LayoutRect::default();
}

#[cfg(all(feature = "skia-metal", target_os = "macos"))]
mod metal_iosurface_tests {
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::atomic::{fence, AtomicIsize, AtomicUsize, Ordering};
    use std::sync::Arc;

    use nve_abi::ColorRgba;
    use nve_resources::external_frame::{
        ExternalFrame, ExternalFrameLease, ExternalTextureId, FrameBackingKind, FrameColorRange,
        FrameColorSpace, FramePixelFormat, FrameTransfer, NveFramePlane, NveMappedPlane,
        NVE_FRAME_FLAG_CPU_MAPPABLE, NVE_FRAME_FLAG_GPU_BACKED, NVE_VIDEO_FRAME_MAX_PLANES,
        NVE_VIDEO_FRAME_VERSION,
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
        out_planes: *mut NveMappedPlane,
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
                *out_planes.add(i) = NveMappedPlane {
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

        let mut planes = [NveFramePlane::default(); NVE_VIDEO_FRAME_MAX_PLANES];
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
                    planes[0] = NveFramePlane {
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
                    planes[0] = NveFramePlane {
                        offset: 0,
                        stride_bytes: y_stride as u32,
                        pixel_stride: 1,
                        _pad: 0,
                    };
                    planes[1] = NveFramePlane {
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
            version: NVE_VIDEO_FRAME_VERSION,
            plane_count,
            pixel_format: pixel_format as u8,
            color_space: if pixel_format == FramePixelFormat::Nv12 {
                FrameColorSpace::Rec601 as u8
            } else {
                FrameColorSpace::Srgb as u8
            },
            transfer: FrameTransfer::Srgb as u8,
            color_range: FrameColorRange::Full as u8,
            flags: NVE_FRAME_FLAG_GPU_BACKED | NVE_FRAME_FLAG_CPU_MAPPABLE,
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

    #[test]
    fn external_texture_metal_bgra8_and_nv12_iosurface_quadrants_clip_overlay_and_cpu_parity() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let clear = ColorRgba::rgb(12, 16, 24);
        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(42, 2, false, 0, 24.0);
        let tex_id = ExternalTextureId::new(42);

        for (seq, fmt, label) in [
            (1u64, FramePixelFormat::Bgra8, "Metal IOSurface BGRA8"),
            (2u64, FramePixelFormat::Nv12, "Metal IOSurface NV12"),
        ] {
            let lease = create_iosurface_quadrant_lease(160, 160, fmt, seq, Arc::clone(&live_refs));
            hub.publish(tex_id, lease);

            let mut gpu = metal_gpu_surface();
            let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu surface");
            let (scene, registry) = backend.scene_paint_parts();

            gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                .expect("Metal render");
            cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                .expect("CPU render");

            assert_eq!(gpu.cache_stats().plugin_entries, 0, "{label}: no PluginPictureCache entry");
            assert_eq!(gpu.cache_stats().plugin_recordings, 0, "{label}: no plugin recording");

            let mut gpu_buf = PixelBuffer::new(160, 160);
            let mut cpu_buf = PixelBuffer::new(160, 160);
            gpu.copy_to_pixel_buffer(&mut gpu_buf).expect("Metal readback");
            cpu.copy_to_pixel_buffer(&mut cpu_buf).expect("CPU readback");

            assert_rgb_close(gpu_buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 4, &format!("{label} TL"));
            assert_rgb_close(gpu_buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 4, &format!("{label} TR"));
            assert_rgb_close(gpu_buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 4, &format!("{label} BL"));
            assert_rgb_close(gpu_buf.get_rgb(150, 150).expect("BR"), QUAD_BR, 4, &format!("{label} BR"));

            // Rounded corner outside border_radius=24 must match clear color, not preview pixels.
            assert_eq!(gpu_buf.get_rgb(2, 2), Some((12, 16, 24)), "{label}: rounded corner");

            // Translucent badge overlay composited above the live external texture.
            let ov = gpu_buf.get_rgb(120, 120).expect("overlay");
            assert_rgb_close(ov, (120, 180, 220), 6, &format!("{label} overlay"));

            // CPU <-> Metal parity across all quadrants, corners, and overlay.
            for (x, y) in [(2, 2), (40, 40), (120, 40), (40, 120), (120, 120), (150, 150)] {
                assert_rgb_close(
                    gpu_buf.get_rgb(x, y).expect("gpu px"),
                    cpu_buf.get_rgb(x, y).expect("cpu px"),
                    4,
                    &format!("{label} CPU<->Metal parity at ({x},{y})"),
                );
            }

            // Drop GPU surface and clear hub; live IOSurface ref count must return to exact 0.
            drop(gpu);
            hub.clear();
            assert_eq!(
                live_refs.load(Ordering::Acquire),
                0,
                "{label}: zero leaked IOSurface refs after presenter drop"
            );
        }
    }

    #[test]
    fn external_texture_metal_context_loss_3_rounds_zero_leaked_leases() {
        let live_refs = Arc::new(AtomicIsize::new(0));
        let clear = ColorRgba::rgb(12, 16, 24);
        let cfg = GpuSurfaceConfig {
            width: 160,
            height: 160,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::Metal,
            allow_cpu_fallback: false,
            ..Default::default()
        };
        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(77, 2, false, 0, 24.0);
        let tex_id = ExternalTextureId::new(77);

        let lease = create_iosurface_quadrant_lease(
            160,
            160,
            FramePixelFormat::Nv12,
            1,
            Arc::clone(&live_refs),
        );
        hub.publish(tex_id, lease);
        assert_eq!(live_refs.load(Ordering::Acquire), 1, "hub holds 1 lease");

        let (scene, registry) = backend.scene_paint_parts();

        let mut sw0 = MetalSwapchain::new_offscreen(cfg).expect("baseline MetalSwapchain");
        sw0.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
            .expect("baseline Metal render");
        let mut baseline = PixelBuffer::new(160, 160);
        sw0.copy_to_pixel_buffer(&mut baseline).expect("baseline readback");
        assert!(
            live_refs.load(Ordering::Acquire) >= 2,
            "live GPU external texture cache must retain ExternalFrameLease"
        );

        let mut sw = sw0;
        for round in 1..=3 {
            // Abandon the live Ganesh DirectContext directly, then evict & abandon for loss.
            sw.inner_mut().direct_context_mut().abandon();
            assert!(sw.is_context_lost(), "round {round}: detect abandon");
            sw.evict_and_abandon_for_loss(GpuContextLossReason::ContextAbandoned);
            assert_eq!(
                live_refs.load(Ordering::Acquire),
                1,
                "round {round}: evict_and_abandon_for_loss must release GPU-held ExternalFrameLease immediately"
            );
            assert!(
                sw.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                    .is_err_and(|e| e.is_context_lost()),
                "round {round}: lost swapchain refuses render"
            );
            drop(sw);

            // Rebuild fresh Metal swapchain and re-render identical pixels.
            sw = MetalSwapchain::new_offscreen(cfg).expect("rebuilt MetalSwapchain");
            sw.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
                .expect("post-recovery Metal render");
            let mut recovered = PixelBuffer::new(160, 160);
            sw.copy_to_pixel_buffer(&mut recovered).expect("post-recovery readback");
            assert_eq!(
                recovered.pixels(),
                baseline.pixels(),
                "round {round}: post-recovery pixels must match baseline identically"
            );
        }

        drop(sw);
        hub.clear();
        assert_eq!(
            live_refs.load(Ordering::Acquire),
            0,
            "all ExternalFrameLease refs must balance to exact 0 after 3 recovery rounds"
        );
    }
}
