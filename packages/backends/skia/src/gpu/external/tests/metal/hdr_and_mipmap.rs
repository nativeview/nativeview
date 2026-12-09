use super::*;

fn rgb_to_p010_samples(
    r: u8,
    g: u8,
    b: u8,
    cs: FrameColorSpace,
    range: FrameColorRange,
) -> (u16, u16, u16) {
    let (rf, gf, bf) = (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0);
    let (kr, kb) = match cs {
        FrameColorSpace::Rec709 => (0.2126, 0.0722),
        FrameColorSpace::Bt2020 => (0.2627, 0.0593),
        _ => (0.299, 0.114),
    };
    let kg = 1.0 - kr - kb;
    let y = kr * rf + kg * gf + kb * bf;
    let cb = (bf - y) / (2.0 * (1.0 - kb));
    let cr = (rf - y) / (2.0 * (1.0 - kr));
    let (y10, cb10, cr10) = if range == FrameColorRange::Full {
        (
            (y * 1023.0).round().clamp(0.0, 1023.0) as u16,
            (512.0 + cb * 1023.0).round().clamp(0.0, 1023.0) as u16,
            (512.0 + cr * 1023.0).round().clamp(0.0, 1023.0) as u16,
        )
    } else {
        (
            (64.0 + y * 876.0).round().clamp(64.0, 940.0) as u16,
            (512.0 + cb * 896.0).round().clamp(64.0, 960.0) as u16,
            (512.0 + cr * 896.0).round().clamp(64.0, 960.0) as u16,
        )
    };
    (y10 << 6, cb10 << 6, cr10 << 6)
}

#[test]
fn external_texture_metal_p010_zero_copy_parity_and_exact_cf_retain_teardown() {
    let live_refs = Arc::new(AtomicIsize::new(0));
    let clear = ColorRgba::rgb(12, 16, 24);
    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(99, 2, 0, 0, 20.0);
    let tex_id = ExternalTextureId::new(99);
    let (scene, reg) = backend.scene_paint_parts();

    for (seq, cs, range, cv_fmt, label) in [
        (1u64, FrameColorSpace::Bt2020, FrameColorRange::Video, PIX_FMT_X420, "P010 BT2020 Video"),
        (2u64, FrameColorSpace::Bt2020, FrameColorRange::Full, PIX_FMT_XF20, "P010 BT2020 Full"),
        (3u64, FrameColorSpace::Rec709, FrameColorRange::Video, PIX_FMT_X420, "P010 Rec709 Video"),
    ] {
        let (w, h) = (160u32, 160u32);
        // SAFETY: allocate real Metal-compatible 10-bit P010 CVPixelBuffer ('x420'/'xf20').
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
            assert_eq!(status, 0, "{label}: CVPixelBufferCreate failed ({status})");
            assert!(!pb.is_null());
            let surface = CVPixelBufferGetIOSurface(pb);
            assert!(!surface.is_null(), "{label}: CVPixelBuffer must be IOSurface-backed");
            // Extra observer retain so we can inspect exact `CFGetRetainCount(pb)` after drop.
            CFRetain(pb.cast());
            (pb, surface)
        };

        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        // SAFETY: lock IOSurface backing to write 10-bit MSB-aligned P010 quadrant samples.
        unsafe {
            assert_eq!(IOSurfaceLock(iosurface, 0, ptr::null_mut()), 0);
            let y_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 0);
            let y_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 0);
            let uv_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 1);
            let uv_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 1);
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                for x in 0..w as usize {
                    let (r, g, b) = quadrant_rgb(x as u32, y as u32, w, h);
                    let (y16, _, _) = rgb_to_p010_samples(r, g, b, cs, range);
                    row[x * 2..x * 2 + 2].copy_from_slice(&y16.to_le_bytes());
                }
            }
            for cy in 0..(h as usize).div_ceil(2) {
                let row = std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                for cx in 0..(w as usize).div_ceil(2) {
                    let (r, g, b) = quadrant_rgb((cx * 2) as u32, (cy * 2) as u32, w, h);
                    let (_, cb16, cr16) = rgb_to_p010_samples(r, g, b, cs, range);
                    row[cx * 4..cx * 4 + 2].copy_from_slice(&cb16.to_le_bytes());
                    row[cx * 4 + 2..cx * 4 + 4].copy_from_slice(&cr16.to_le_bytes());
                }
            }
            assert_eq!(IOSurfaceUnlock(iosurface, 0, ptr::null_mut()), 0);
            planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride as u32, pixel_stride: 2, _pad: 0 };
            planes[1] = NvFramePlane { offset: 0, stride_bytes: uv_stride as u32, pixel_stride: 4, _pad: 0 };
        }

        struct P010Ctx {
            pb: *mut c_void,
            surface: *mut c_void,
            refs: AtomicUsize,
            live: Arc<AtomicIsize>,
        }
        unsafe extern "C" fn p010_retain(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `P010Ctx`.
            let st = unsafe { &*(ctx as *const P010Ctx) };
            st.refs.fetch_add(1, Ordering::Relaxed);
            st.live.fetch_add(1, Ordering::Relaxed);
            // SAFETY: `st.pb` is a live `CVPixelBufferRef`.
            unsafe { CFRetain(st.pb.cast()) };
        }
        unsafe extern "C" fn p010_release(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `P010Ctx`.
            let st = unsafe { &*(ctx as *const P010Ctx) };
            st.live.fetch_sub(1, Ordering::AcqRel);
            // SAFETY: paired with initial creation or `p010_retain`.
            unsafe { CFRelease(st.pb.cast()) };
            if st.refs.fetch_sub(1, Ordering::Release) == 1 {
                fence(Ordering::Acquire);
                // SAFETY: last reference dropped.
                drop(unsafe { Box::from_raw(ctx as *mut P010Ctx) });
            }
        }
        unsafe extern "C" fn p010_map(
            ctx: *mut c_void,
            out_planes: *mut NvMappedPlane,
            max_planes: u32,
            out_count: *mut u32,
        ) -> bool {
            // SAFETY: `ctx` is a live `P010Ctx`.
            let st = unsafe { &*(ctx as *const P010Ctx) };
            // SAFETY: `st.surface` is kept alive by `st.pb`.
            if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 {
                return false;
            }
            let count = 2u32.min(max_planes);
            for i in 0..count as usize {
                // SAFETY: `st.surface` is locked read-only above.
                let (base, stride, height) = unsafe {
                    (
                        IOSurfaceGetBaseAddressOfPlane(st.surface, i),
                        IOSurfaceGetBytesPerRowOfPlane(st.surface, i),
                        IOSurfaceGetHeightOfPlane(st.surface, i),
                    )
                };
                // SAFETY: `out_planes` has capacity `>= count`.
                unsafe {
                    *out_planes.add(i) = NvMappedPlane {
                        data: base.cast_const(),
                        len: stride * height,
                        stride_bytes: stride as u32,
                        pixel_stride: if i == 0 { 2 } else { 4 },
                        _pad: 0,
                    };
                }
            }
            // SAFETY: `out_count` is valid.
            unsafe { *out_count = count };
            true
        }
        unsafe extern "C" fn p010_unmap(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `P010Ctx`.
            let st = unsafe { &*(ctx as *const P010Ctx) };
            // SAFETY: paired 1-to-1 with `p010_map`.
            unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
        }

        live_refs.fetch_add(1, Ordering::Relaxed);
        let ctx = Box::into_raw(Box::new(P010Ctx {
            pb,
            surface: iosurface,
            refs: AtomicUsize::new(1),
            live: Arc::clone(&live_refs),
        })) as *mut c_void;
        let frame = ExternalFrame {
            version: NV_VIDEO_FRAME_VERSION,
            plane_count: 2,
            pixel_format: FramePixelFormat::P010 as u8,
            color_space: cs as u8,
            transfer: FrameTransfer::Srgb as u8,
            color_range: range as u8,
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
            retain_fn: Some(p010_retain),
            release_fn: Some(p010_release),
            map_cpu_fn: Some(p010_map),
            unmap_cpu_fn: Some(p010_unmap),
            _reserved_ptr: ptr::null_mut(),
        };
        // SAFETY: transfers 1 retain count on `pb` into `ExternalFrameLease`.
        let lease = unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid P010 lease");
        hub.publish(tex_id, lease);

        let mut gpu = metal_gpu_surface();
        let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
        gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
            .expect("Metal P010 render");
        cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
            .expect("CPU P010 render");

        assert_eq!(
            live_refs.load(Ordering::Acquire),
            2,
            "{label}: zero-copy Metal P010 must retain lease in GPU cache (not CPU fallback)"
        );

        let mut gpu_buf = PixelBuffer::new(160, 160);
        let mut cpu_buf = PixelBuffer::new(160, 160);
        gpu.copy_to_pixel_buffer(&mut gpu_buf).expect("Metal readback");
        cpu.copy_to_pixel_buffer(&mut cpu_buf).expect("CPU readback");

        assert_rgb_close(gpu_buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 6, &format!("{label} TL"));
        assert_rgb_close(gpu_buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 6, &format!("{label} TR"));
        assert_rgb_close(gpu_buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 6, &format!("{label} BL"));
        assert_rgb_close(gpu_buf.get_rgb(150, 150).expect("BR"), QUAD_BR, 6, &format!("{label} BR"));
        for (x, y) in [(2, 2), (40, 40), (120, 40), (40, 120), (120, 120), (150, 150)] {
            assert_rgb_close(
                gpu_buf.get_rgb(x, y).expect("gpu px"),
                cpu_buf.get_rgb(x, y).expect("cpu px"),
                6,
                &format!("{label} CPU<->Metal P010 parity at ({x},{y})"),
            );
        }

        drop(gpu);
        hub.clear();
        assert_eq!(live_refs.load(Ordering::Acquire), 0, "{label}: zero leaked leases");
        // SAFETY: observer still holds its 1 retain on `pb`; engine/Metal/cache retains must be 0.
        let remaining_cf_refs = unsafe { CFGetRetainCount(pb.cast()) };
        assert_eq!(
            remaining_cf_refs - 1,
            0,
            "{label}: Metal/Skia CFGetRetainCount delta must return to exact 0 after teardown"
        );
        // SAFETY: release observer's final retain on `pb`.
        unsafe { CFRelease(pb.cast()) };
    }
}

#[test]
fn external_texture_metal_p010_hdr_pq_hlg_iosurface_odd_and_fourcc_mismatch() {
    let live_refs = Arc::new(AtomicIsize::new(0));
    let clear = ColorRgba::rgb(12, 16, 24);
    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(105, 2, 0, 0, 0.0);
    let tex_id = ExternalTextureId::new(105);
    let (scene, reg) = backend.scene_paint_parts();

    // Helper creating a real Metal-compatible P010 CVPixelBuffer or IOSurface lease.
    let make_p010_lease = |w: u32,
                           h: u32,
                           backing: FrameBackingKind,
                           cv_fmt: u32,
                           cs: FrameColorSpace,
                           range: FrameColorRange,
                           transfer: FrameTransfer,
                           rgb: (u8, u8, u8),
                           seq: u64,
                           live: Arc<AtomicIsize>|
     -> ExternalFrameLease {
        // SAFETY: CoreFoundation + CoreVideo allocate a Metal-compatible pixel buffer.
        let (pb, iosurface) = unsafe {
            let empty_dict = CFDictionaryCreate(
                ptr::null(), ptr::null(), ptr::null(), 0,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            let keys = [kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey];
            let vals = [empty_dict.cast_const(), kCFBooleanTrue];
            let attrs = CFDictionaryCreate(
                ptr::null(), keys.as_ptr(), vals.as_ptr(), 2,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            );
            let mut pb = ptr::null_mut();
            assert_eq!(CVPixelBufferCreate(ptr::null(), w as usize, h as usize, cv_fmt, attrs.cast_const(), &mut pb), 0);
            CFRelease(attrs.cast());
            CFRelease(empty_dict.cast());
            let surface = CVPixelBufferGetIOSurface(pb);
            assert!(!surface.is_null());
            (pb, surface)
        };
        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        // SAFETY: lock IOSurface and fill Y/UV planes.
        unsafe {
            assert_eq!(IOSurfaceLock(iosurface, 0, ptr::null_mut()), 0);
            let y_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 0);
            let y_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 0);
            let uv_base = IOSurfaceGetBaseAddressOfPlane(iosurface, 1);
            let uv_stride = IOSurfaceGetBytesPerRowOfPlane(iosurface, 1);
            if cv_fmt == PIX_FMT_X420 || cv_fmt == PIX_FMT_XF20 {
                let (y16, cb16, cr16) = rgb_to_p010_samples(rgb.0, rgb.1, rgb.2, cs, range);
                for y in 0..h as usize {
                    let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                    for x in 0..w as usize {
                        row[x * 2..x * 2 + 2].copy_from_slice(&y16.to_le_bytes());
                    }
                }
                for cy in 0..(h as usize).div_ceil(2) {
                    let row = std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                    for cx in 0..(w as usize).div_ceil(2) {
                        row[cx * 4..cx * 4 + 2].copy_from_slice(&cb16.to_le_bytes());
                        row[cx * 4 + 2..cx * 4 + 4].copy_from_slice(&cr16.to_le_bytes());
                    }
                }
                planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride as u32, pixel_stride: 2, _pad: 0 };
                planes[1] = NvFramePlane { offset: 0, stride_bytes: uv_stride as u32, pixel_stride: 4, _pad: 0 };
            } else {
                planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride as u32, pixel_stride: 1, _pad: 0 };
                planes[1] = NvFramePlane { offset: 0, stride_bytes: uv_stride as u32, pixel_stride: 2, _pad: 0 };
            }
            assert_eq!(IOSurfaceUnlock(iosurface, 0, ptr::null_mut()), 0);
        }
        struct HdrCtx { pb: *mut c_void, surface: *mut c_void, refs: AtomicUsize, live: Arc<AtomicIsize> }
        unsafe extern "C" fn retain(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `HdrCtx` owned by `ExternalFrameLease`.
            let st = unsafe { &*(ctx as *const HdrCtx) };
            st.refs.fetch_add(1, Ordering::Relaxed);
            st.live.fetch_add(1, Ordering::Relaxed);
            // SAFETY: `st.pb` is a live `CVPixelBufferRef`.
            unsafe { CFRetain(st.pb.cast()) };
        }
        unsafe extern "C" fn release(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `HdrCtx` owned by `ExternalFrameLease`.
            let st = unsafe { &*(ctx as *const HdrCtx) };
            st.live.fetch_sub(1, Ordering::AcqRel);
            // SAFETY: paired with initial creation or `retain`.
            unsafe { CFRelease(st.pb.cast()) };
            if st.refs.fetch_sub(1, Ordering::Release) == 1 {
                fence(Ordering::Acquire);
                // SAFETY: last ref dropped; reclaim `HdrCtx`.
                drop(unsafe { Box::from_raw(ctx as *mut HdrCtx) });
            }
        }
        unsafe extern "C" fn map_cpu(ctx: *mut c_void, out: *mut NvMappedPlane, max: u32, cnt: *mut u32) -> bool {
            // SAFETY: `ctx` is a live `HdrCtx` and `st.surface` is kept alive by `st.pb`.
            let st = unsafe { &*(ctx as *const HdrCtx) };
            // SAFETY: lock backing `IOSurfaceRef` for read-only CPU access.
            if unsafe { IOSurfaceLock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) } != 0 { return false; }
            let n = 2u32.min(max);
            for i in 0..n as usize {
                // SAFETY: `st.surface` is locked read-only above.
                let (b, s, h) = unsafe {
                    (IOSurfaceGetBaseAddressOfPlane(st.surface, i), IOSurfaceGetBytesPerRowOfPlane(st.surface, i), IOSurfaceGetHeightOfPlane(st.surface, i))
                };
                // SAFETY: caller provides `out` with capacity `>= n`.
                unsafe { *out.add(i) = NvMappedPlane { data: b.cast_const(), len: s * h, stride_bytes: s as u32, pixel_stride: if i == 0 { 2 } else { 4 }, _pad: 0 }; }
            }
            // SAFETY: `cnt` is a valid writable output pointer.
            unsafe { *cnt = n };
            true
        }
        unsafe extern "C" fn unmap_cpu(ctx: *mut c_void) {
            // SAFETY: `ctx` is a live `HdrCtx`.
            let st = unsafe { &*(ctx as *const HdrCtx) };
            // SAFETY: paired 1-to-1 with `map_cpu`.
            unsafe { IOSurfaceUnlock(st.surface, IOSURFACE_LOCK_READ_ONLY, ptr::null_mut()) };
        }
        live.fetch_add(1, Ordering::Relaxed);
        let ctx = Box::into_raw(Box::new(HdrCtx { pb, surface: iosurface, refs: AtomicUsize::new(1), live })) as *mut c_void;
        let raw_handle = if backing == FrameBackingKind::Iosurface { iosurface as usize as u64 } else { pb as usize as u64 };
        let frame = ExternalFrame {
            version: NV_VIDEO_FRAME_VERSION, plane_count: 2, pixel_format: FramePixelFormat::P010 as u8,
            color_space: cs as u8, transfer: transfer as u8, color_range: range as u8,
            flags: NV_FRAME_FLAG_GPU_BACKED | NV_FRAME_FLAG_CPU_MAPPABLE, _pad0: 0, width: w, height: h,
            rotation_deg: 0, _pad1: 0, source_id: 9, timestamp_ns: seq * 16_666_667, frame_seq: seq,
            planes, backing_kind: backing as u8, _pad2: [0; 3], raw_handle, aux_handle: 0, lease_ctx: ctx,
            retain_fn: Some(retain), release_fn: Some(release), map_cpu_fn: Some(map_cpu), unmap_cpu_fn: Some(unmap_cpu),
            _reserved_ptr: ptr::null_mut(),
        };
        // SAFETY: transfers 1 retain on `pb` into `ExternalFrameLease`.
        unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid P010 HDR lease")
    };

    // 1. HDR10 PQ & HLG P010: verify Skia CICP color management transforms PQ/HLG to sRGB
    //    (distinct from raw untagged code values!) while staying zero-copy (`live_refs == 2`).
    let mut gpu = metal_gpu_surface();
    let mut buf = PixelBuffer::new(160, 160);
    // PQ 0.50 code (~128 raw) = ~92 nits / 203 nits = 0.454 linear -> sRGB ~180 (not raw 128!).
    let pq_lease = make_p010_lease(
        160, 160, FrameBackingKind::CvPixelBuffer, PIX_FMT_X420,
        FrameColorSpace::Bt2020, FrameColorRange::Video, FrameTransfer::Pq,
        (128, 128, 128), 1, Arc::clone(&live_refs),
    );
    hub.publish(tex_id, pq_lease);
    gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg))).expect("PQ render");
    assert_eq!(live_refs.load(Ordering::Acquire), 2, "PQ P010 must stay zero-copy GPU-backed");
    gpu.copy_to_pixel_buffer(&mut buf).expect("PQ readback");
    let pq_px = buf.get_rgb(40, 40).expect("PQ pixel");
    assert!(
        pq_px.0 >= 165 && pq_px.1 >= 165 && pq_px.2 >= 165,
        "PQ 0.50 (~92 nits) must be color-managed to bright sRGB (~180), not washed-out raw ~128; got {pq_px:?}"
    );

    // HLG 0.75 code (~191 raw) = BT.2100 reference white -> color-managed near sRGB white (~245-255).
    let hlg_lease = make_p010_lease(
        160, 160, FrameBackingKind::CvPixelBuffer, PIX_FMT_X420,
        FrameColorSpace::Bt2020, FrameColorRange::Video, FrameTransfer::Hlg,
        (191, 191, 191), 2, Arc::clone(&live_refs),
    );
    hub.publish(tex_id, hlg_lease);
    gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg))).expect("HLG render");
    assert_eq!(live_refs.load(Ordering::Acquire), 2, "HLG P010 must stay zero-copy GPU-backed");
    gpu.copy_to_pixel_buffer(&mut buf).expect("HLG readback");
    let hlg_px = buf.get_rgb(40, 40).expect("HLG pixel");
    assert!(
        hlg_px.0 >= 230 && hlg_px.1 >= 230 && hlg_px.2 >= 230,
        "HLG 0.75 reference white must be color-managed near sRGB white (~255), not raw ~191; got {hlg_px:?}"
    );

    // 2. IOSurface-backed P010 + odd 3x3 dimensions: zero-copy import (`live_refs == 2`) + CPU parity.
    let iosurf_odd = make_p010_lease(
        3, 3, FrameBackingKind::Iosurface, PIX_FMT_X420,
        FrameColorSpace::Rec709, FrameColorRange::Video, FrameTransfer::Srgb,
        (210, 60, 90), 3, Arc::clone(&live_refs),
    );
    hub.publish(tex_id, iosurf_odd);
    gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg))).expect("IOSurface odd P010");
    assert_eq!(live_refs.load(Ordering::Acquire), 2, "IOSurface odd 3x3 P010 must be zero-copy");
    gpu.copy_to_pixel_buffer(&mut buf).expect("IOSurface odd P010 readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("odd P010 px"), (210, 60, 90), 8, "IOSurface odd 3x3 P010");

    // 3. FourCC mismatch (`'420v'` 8-bit buffer declared as `P010`): Metal zero-copy MUST reject
    //    and NOT retain a GPU lease (`live_refs == 1`).
    let bad_fourcc = make_p010_lease(
        16, 16, FrameBackingKind::CvPixelBuffer, PIX_FMT_420V,
        FrameColorSpace::Rec709, FrameColorRange::Video, FrameTransfer::Srgb,
        (100, 150, 200), 4, Arc::clone(&live_refs),
    );
    hub.publish(tex_id, bad_fourcc);
    gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg))).expect("mismatch fallback render");
    assert_eq!(
        live_refs.load(Ordering::Acquire),
        1,
        "FourCC mismatch ('420v' for P010) must reject zero-copy Metal import without retaining GPU lease"
    );

    drop(gpu);
    hub.clear();
    assert_eq!(live_refs.load(Ordering::Acquire), 0);
}

#[test]
fn metal_external_texture_mipmap_upgrade_and_failure_latch() {
    use crate::gpu::metal::MetalSwapchain;
    use crate::gpu::{GpuBackendKind, GpuSurfaceConfig};

    let cfg = GpuSurfaceConfig {
        width: 64,
        height: 64,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    let mut sw = MetalSwapchain::new_offscreen(cfg).expect("MetalSwapchain");
    let tex_id = ExternalTextureId::new(909);
    let lease = super::super::make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false);

    {
        let mut caches = sw.renderer.caches.borrow_mut();
        caches.external_textures.begin_frame();
        let dc = sw.inner.direct_context_mut();
        let tag = caches.sync_gpu_context(Some(dc));

        // 1. Initial resolve with `needs_mipmaps == false` allocates non-mipmapped GPU texture.
        let (img0, allow0) = caches
            .external_textures
            .resolve_texture(tex_id, lease.clone(), tag, false, false, Some(dc))
            .expect("initial resolve");
        assert!(allow0);
        assert!(!img0.has_mipmaps());
        assert_eq!(caches.external_textures.entry_flags(tex_id), Some((true, false, false, false)));

        // 2. Second resolve of the SAME `FrameStamp` with `needs_mipmaps == true` upgrades in-place!
        let (img1, allow1) = caches
            .external_textures
            .resolve_texture(tex_id, lease.clone(), tag, false, true, Some(dc))
            .expect("upgraded resolve");
        assert!(allow1);
        assert!(img1.has_mipmaps(), "single-plane GPU texture must upgrade to mipmapped in-place");
        assert_eq!(caches.external_textures.entry_flags(tex_id), Some((true, false, true, false)));

        // 3. Bi-planar Metal NV12 YUVA preserves `is_yuva == true` with `allow_mipmaps == true`
        //    (never flattened by `texture_from_image`).
        let yuva_refs = Arc::new(AtomicIsize::new(0));
        let yuva_id = ExternalTextureId::new(911);
        let nv12_lease = create_iosurface_quadrant_lease(
            64, 64, FramePixelFormat::Nv12, 1, Arc::clone(&yuva_refs),
        );
        let (_yuva_img, yuva_allow) = caches
            .external_textures
            .resolve_texture(yuva_id, nv12_lease, tag, false, true, Some(dc))
            .expect("NV12 YUVA resolve");
        assert!(yuva_allow);
        assert_eq!(caches.external_textures.entry_flags(yuva_id), Some((true, true, false, false)));

        // 4. `mipmap_upgrade_failed` latch: when upgrade returns `None`, it latches `true`,
        //    returns `allow_mipmaps == false`, and never retries on subsequent draws of the same stamp!
        let tex_id2 = ExternalTextureId::new(910);
        let (img2, allow2) = caches
            .external_textures
            .resolve_texture(tex_id2, lease.clone(), tag, false, false, Some(dc))
            .expect("second non-mipmapped resolve");
        assert!(allow2 && !img2.has_mipmaps());
        let mut attempts = 0usize;
        let first_attempt = caches.external_textures.try_upgrade_with_for_test(tex_id2, true, |_| {
            attempts += 1;
            None
        });
        assert_eq!(first_attempt, Some(false));
        assert_eq!(attempts, 1);
        assert_eq!(caches.external_textures.entry_flags(tex_id2), Some((true, false, false, true)));
        let second_attempt = caches.external_textures.try_upgrade_with_for_test(tex_id2, true, |_| {
            attempts += 1;
            None
        });
        assert_eq!(second_attempt, Some(false));
        assert_eq!(attempts, 1, "latched mipmap_upgrade_failed must suppress retries on same FrameStamp");
        let (_img2_cached, allow2_cached) = caches
            .external_textures
            .resolve_texture(tex_id2, lease.clone(), tag, false, true, Some(dc))
            .expect("latched cache hit");
        assert!(!allow2_cached, "cache hit with mipmap_upgrade_failed must downgrade to MipmapMode::None");

        // 5. Upgrade returning `Some(non_mipmapped_img)` (e.g. GPU without mipmap support)
        //    must also latch `mipmap_upgrade_failed = true` instead of retrying forever.
        let tex_id3 = ExternalTextureId::new(912);
        let (_img3, allow3) = caches
            .external_textures
            .resolve_texture(tex_id3, lease, tag, false, false, Some(dc))
            .expect("third non-mipmapped resolve");
        assert!(allow3);
        let mut non_mip_attempts = 0usize;
        let res3 = caches.external_textures.try_upgrade_with_for_test(tex_id3, true, |img| {
            non_mip_attempts += 1;
            Some(img.clone()) // still has_mipmaps() == false
        });
        assert_eq!(res3, Some(false));
        assert_eq!(non_mip_attempts, 1);
        assert_eq!(caches.external_textures.entry_flags(tex_id3), Some((true, false, false, true)));
        let res3_again = caches.external_textures.try_upgrade_with_for_test(tex_id3, true, |img| {
            non_mip_attempts += 1;
            Some(img.clone())
        });
        assert_eq!(res3_again, Some(false));
        assert_eq!(non_mip_attempts, 1);

        // 6. End-to-end Metal GPU draw of upgraded BGRA8 and NV12 YUVA textures with MipmapMode::Linear
        //    (verifies SkImage_GaneshYUVA::setupMipmapsForPlanes and upgraded BGRA8 sample cleanly).
        let mut off = skia_safe::gpu::surfaces::render_target(
            dc,
            skia_safe::gpu::Budgeted::Yes,
            &skia_safe::ImageInfo::new_n32_premul((16, 16), None),
            None,
            skia_safe::gpu::SurfaceOrigin::TopLeft,
            None,
            None,
            None,
        )
        .expect("metal render target");
        let samp = skia_safe::SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::Linear);
        off.canvas().clear(skia_safe::Color::BLACK);
        off.canvas().draw_image_rect_with_sampling_options(
            &img1,
            None,
            skia_safe::Rect::from_xywh(0.0, 0.0, 16.0, 16.0),
            samp,
            &skia_safe::Paint::default(),
        );
        off.canvas().draw_image_rect_with_sampling_options(
            &_yuva_img,
            None,
            skia_safe::Rect::from_xywh(0.0, 0.0, 16.0, 16.0),
            samp,
            &skia_safe::Paint::default(),
        );
        let _ = dc.flush_and_submit();
        let mut px = [0u8; 4];
        let read_ok = off.read_pixels(
            &skia_safe::ImageInfo::new((1, 1), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Premul, None),
            &mut px,
            4,
            (2, 2),
        );
        assert!(read_ok && px[3] == 255 && (px[0] > 0 || px[1] > 0 || px[2] > 0), "Metal YUVA mipmapped draw readback failed: {px:?}");
    }
    drop(sw);
}
