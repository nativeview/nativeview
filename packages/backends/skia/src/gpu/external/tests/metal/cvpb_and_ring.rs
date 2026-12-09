use super::*;

#[test]
fn external_texture_metal_cvpixelbuffer_rec709_limited_and_stale_lease_eviction() {
    let live_refs = Arc::new(AtomicIsize::new(0));
    let clear = ColorRgba::rgb(12, 16, 24);
    let (mut store, mut backend, hub) = build_scene_with_ext_node_and_overlay(88, 2, 0, 0, 20.0);
    let tex_id = ExternalTextureId::new(88);

    // 1. Direct `FrameBackingKind::CvPixelBuffer` + Rec.709 video-range NV12 Metal <-> CPU parity.
    let lease = create_cv_pixel_buffer_quadrant_lease(
        160,
        160,
        FramePixelFormat::Nv12,
        FrameColorSpace::Rec709,
        FrameColorRange::Video,
        1,
        Arc::clone(&live_refs),
    );
    hub.publish(tex_id, lease);
    assert_eq!(live_refs.load(Ordering::Acquire), 1);

    let mut gpu = metal_gpu_surface();
    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let (scene, reg) = backend.scene_paint_parts();
    gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
        .expect("Metal CVPixelBuffer render");
    cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
        .expect("CPU CVPixelBuffer render");

    assert_eq!(
        live_refs.load(Ordering::Acquire),
        2,
        "Metal GPU cache must retain CVPixelBuffer lease"
    );

    let mut gpu_buf = PixelBuffer::new(160, 160);
    let mut cpu_buf = PixelBuffer::new(160, 160);
    gpu.copy_to_pixel_buffer(&mut gpu_buf).expect("Metal readback");
    cpu.copy_to_pixel_buffer(&mut cpu_buf).expect("CPU readback");
    assert_rgb_close(gpu_buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 5, "CVPB Rec.709 TL");
    assert_rgb_close(gpu_buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 5, "CVPB Rec.709 TR");
    assert_rgb_close(gpu_buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 5, "CVPB Rec.709 BL");
    for (x, y) in [(40, 40), (120, 40), (40, 120), (150, 150)] {
        assert_rgb_close(
            gpu_buf.get_rgb(x, y).expect("gpu"),
            cpu_buf.get_rgb(x, y).expect("cpu"),
            5,
            &format!("CVPB Rec.709 CPU<->Metal parity ({x},{y})"),
        );
    }

    // 2. Removing the stream from the hub MUST evict the GPU-held lease immediately on next frame.
    assert!(hub.remove(tex_id));
    assert_eq!(live_refs.load(Ordering::Acquire), 1, "only GPU cache holds lease before frame");
    gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
        .expect("Metal render after hub.remove");
    assert_eq!(
        live_refs.load(Ordering::Acquire),
        0,
        "stale Metal lease must be evicted to exact 0 refs when acquire_latest returns None"
    );

    // 3. Re-publish, render, then unmount the preview node -> 2-frame unseen sweep evicts lease to 0!
    let lease2 = create_cv_pixel_buffer_quadrant_lease(
        160,
        160,
        FramePixelFormat::Bgra8,
        FrameColorSpace::Srgb,
        FrameColorRange::Full,
        2,
        Arc::clone(&live_refs),
    );
    hub.publish(tex_id, lease2);
    gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, reg)))
        .expect("Metal BGRA8 CVPB render");
    assert_eq!(live_refs.load(Ordering::Acquire), 2);
    assert!(hub.remove(tex_id));
    assert_eq!(live_refs.load(Ordering::Acquire), 1);

    // Unmount preview node so draw_plugin_op is no longer called for it at all.
    let mut tx = store.tx();
    tx.set_children(nativeview_store::NodeId::ROOT, &[]);
    let mut cs = nativeview_store::ChangeSet::default();
    tx.commit_into(&mut cs);
    use nativeview_engine::StoreBackend;
    backend.commit(&store, &cs).expect("commit unmount");
    let (scene2, reg2) = backend.scene_paint_parts();
    // Frame +1 (1 unseen frame): tolerated.
    gpu.render_scene_cached_with_plugins(scene2, 1.0, clear, Some((&store, reg2)))
        .expect("unseen frame 1");
    assert_eq!(live_refs.load(Ordering::Acquire), 1);
    // Frame +2 (2 unseen frames): swept immediately!
    gpu.render_scene_cached_with_plugins(scene2, 1.0, clear, Some((&store, reg2)))
        .expect("unseen frame 2");
    assert_eq!(
        live_refs.load(Ordering::Acquire),
        0,
        "unmounted node lease must be swept after 2 unseen frames (exact 0 leaked refs)"
    );
    drop(gpu);
}

#[test]
fn external_texture_metal_async_retirement_ring_retains_until_ticket_completes() {
    let live_refs = Arc::new(AtomicIsize::new(0));
    let cfg = GpuSurfaceConfig {
        width: 160,
        height: 160,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    let mut sw = MetalSwapchain::new_offscreen(cfg).expect("MetalSwapchain");
    let tex_id = ExternalTextureId::new(91);
    let l1 = create_iosurface_quadrant_lease(160, 160, FramePixelFormat::Nv12, 1, Arc::clone(&live_refs));
    let l2 = create_iosurface_quadrant_lease(160, 160, FramePixelFormat::Nv12, 2, Arc::clone(&live_refs));
    assert_eq!(live_refs.load(Ordering::Acquire), 2);

    // Simulate async WindowLayer ticket 1 in flight (completed_ticket = 0).
    {
        let mut caches = sw.renderer.caches.borrow_mut();
        caches.external_textures.sync_gpu_frame(1, 0);
        caches.external_textures.begin_frame();
        let dc = sw.inner.direct_context_mut();
        let tag = caches.sync_gpu_context(Some(dc));
        assert!(caches.external_textures.resolve_texture(tex_id, l1, tag, true, false, Some(dc)).is_some());
        assert_eq!(caches.external_textures.retired_len(), 0);
    }
    // Frame 2 replaces `l1` with `l2` while ticket 1 is STILL in flight (`completed = 0`).
    {
        let mut caches = sw.renderer.caches.borrow_mut();
        caches.external_textures.sync_gpu_frame(2, 0);
        caches.external_textures.begin_frame();
        let dc = sw.inner.direct_context_mut();
        let tag = caches.sync_gpu_context(Some(dc));
        assert!(caches.external_textures.resolve_texture(tex_id, l2, tag, true, false, Some(dc)).is_some());
        assert_eq!(
            caches.external_textures.retired_len(),
            1,
            "replaced frame from in-flight ticket 1 must remain in retirement ring"
        );
    }
    // Both l1 (in retired) and l2 (active) must still be alive!
    assert_eq!(live_refs.load(Ordering::Acquire), 2);

    // Once GPU completes ticket 1, `finish_gpu_frame(1)` releases l1.
    sw.renderer.caches.borrow_mut().external_textures.finish_gpu_frame(1);
    assert_eq!(sw.renderer.caches.borrow().external_textures.retired_len(), 0);
    assert_eq!(live_refs.load(Ordering::Acquire), 1, "ticket 1 lease must be released");

    drop(sw);
    assert_eq!(live_refs.load(Ordering::Acquire), 0, "all leases released on drop");
}

#[test]
fn external_texture_metal_cvpixelbuffer_dimension_mismatch_falls_back_to_cpu() {
    let live_refs = Arc::new(AtomicIsize::new(0));
    // Real 64x64 BGRA8 CVPixelBuffer, but declare `width=32, height=32` on ExternalFrame so
    // `import_metal_frame` rejects the dimension mismatch and falls back cleanly to CPU.
    let base_lease = create_cv_pixel_buffer_quadrant_lease(
        64,
        64,
        FramePixelFormat::Bgra8,
        FrameColorSpace::Srgb,
        FrameColorRange::Full,
        1,
        Arc::clone(&live_refs),
    );
    let mut bad_frame = *base_lease.frame();
    bad_frame.width = 32;
    bad_frame.height = 32;
    // Retain via the base lease's retain_fn so ownership is balanced cleanly.
    if let Some(retain) = bad_frame.retain_fn {
        // SAFETY: `bad_frame.lease_ctx` is live while `base_lease` is alive.
        unsafe { retain(bad_frame.lease_ctx) };
    }
    // SAFETY: paired retain above transfers one owned lease reference.
    let mismatched = unsafe { ExternalFrameLease::from_raw_owned(bad_frame) }
        .expect("structurally valid mismatched lease");
    drop(base_lease);

    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(95, 2, 0, 0, 0.0);
    hub.publish(ExternalTextureId::new(95), mismatched);

    let mut gpu = metal_gpu_surface();
    let (scene, reg) = backend.scene_paint_parts();
    gpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("Metal render falls back cleanly to CPU on CVPixelBuffer dimension mismatch");
    // CPU fallback copies pixels and releases its temporary lease immediately, so ONLY the hub
    // holds a reference (`live_refs == 1`, NOT 2 as on GPU zero-copy import).
    assert_eq!(
        live_refs.load(Ordering::Acquire),
        1,
        "dimension-mismatched CVPixelBuffer must fall back to CPU without GPU lease retention"
    );
    let mut buf = PixelBuffer::new(160, 160);
    gpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // Top-left 32x32 of the 64x64 quadrant image is entirely QUAD_TL (Red), so stretched to
    // 160x160 BOTH (40,40) AND (120,40) MUST be QUAD_TL (whereas full 64x64 would have QUAD_TR at (120,40)).
    assert_rgb_close(buf.get_rgb(40, 40).expect("fallback TL"), QUAD_TL, 4, "CPU fallback TL");
    assert_rgb_close(buf.get_rgb(120, 40).expect("fallback TR"), QUAD_TL, 4, "CPU fallback discriminating TR");

    drop(gpu);
    hub.clear();
    assert_eq!(live_refs.load(Ordering::Acquire), 0, "zero leaked refs after mismatch fallback");
}

#[test]
fn external_texture_metal_cvpixelbuffer_fourcc_mismatch_falls_back_to_cpu() {
    let live_refs = Arc::new(AtomicIsize::new(0));
    // Real BGRA CVPixelBuffer, misdeclared as FramePixelFormat::Rgba8 (FourCC mismatch!).
    let base_lease = create_cv_pixel_buffer_quadrant_lease(
        64,
        64,
        FramePixelFormat::Bgra8,
        FrameColorSpace::Srgb,
        FrameColorRange::Full,
        1,
        Arc::clone(&live_refs),
    );
    let mut bad_frame = *base_lease.frame();
    bad_frame.pixel_format = FramePixelFormat::Rgba8 as u8;
    if let Some(retain) = bad_frame.retain_fn {
        // SAFETY: `bad_frame.lease_ctx` is live while `base_lease` is alive.
        unsafe { retain(bad_frame.lease_ctx) };
    }
    // SAFETY: paired retain above transfers one owned lease reference.
    let mismatched = unsafe { ExternalFrameLease::from_raw_owned(bad_frame) }
        .expect("valid Rgba8-declared lease");
    drop(base_lease);

    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(96, 2, 0, 0, 0.0);
    hub.publish(ExternalTextureId::new(96), mismatched);

    let mut gpu = metal_gpu_surface();
    let (scene, reg) = backend.scene_paint_parts();
    gpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("FourCC mismatch must fall back cleanly to CPU");
    assert_eq!(
        live_refs.load(Ordering::Acquire),
        1,
        "FourCC-mismatched CVPixelBuffer must NOT be retained by Metal zero-copy cache"
    );
    let mut buf = PixelBuffer::new(160, 160);
    gpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // BGRA bytes interpreted as RGBA swaps R<->B, so QUAD_TL(230,35,35) renders as (35,35,230).
    assert_rgb_close(buf.get_rgb(40, 40).expect("cpu rgba fallback"), (35, 35, 230), 4, "FourCC CPU fallback");

    drop(gpu);
    hub.clear();
    assert_eq!(live_refs.load(Ordering::Acquire), 0);
}

#[test]
fn external_texture_metal_odd_3x3_nv12_iosurface_and_cvpb() {
    let live_refs = Arc::new(AtomicIsize::new(0));
    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(97, 2, 0, 0, 0.0);
    let tex_id = ExternalTextureId::new(97);
    let (scene, reg) = backend.scene_paint_parts();

    for use_cvpb in [false, true] {
        let (label, lease) = if use_cvpb {
            (
                "CVPixelBuffer 3x3 NV12",
                create_cv_pixel_buffer_quadrant_lease(
                    3, 3, FramePixelFormat::Nv12, FrameColorSpace::Rec601, FrameColorRange::Full, 2,
                    Arc::clone(&live_refs),
                ),
            )
        } else {
            (
                "IOSurface 3x3 NV12",
                create_iosurface_quadrant_lease(3, 3, FramePixelFormat::Nv12, 1, Arc::clone(&live_refs)),
            )
        };
        hub.publish(tex_id, lease);
        let mut gpu = metal_gpu_surface();
        gpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("3x3 Metal NV12 render");
        let mut buf = PixelBuffer::new(160, 160);
        gpu.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert_rgb_close(buf.get_rgb(10, 10).expect("TL"), QUAD_TL, 12, &format!("{label} TL"));
        assert_rgb_close(buf.get_rgb(150, 150).expect("BR"), QUAD_BR, 12, &format!("{label} BR"));
        drop(gpu);
        hub.clear();
        assert_eq!(live_refs.load(Ordering::Acquire), 0, "{label}: zero leaked refs");
    }
}

#[test]
fn external_texture_metal_push_completion_prevents_backpressure_gate_deadlock() {
    use nativeview_resources::external_frame::{FrameBackpressureGate, OwnedFramePermit};
    use std::time::{Duration, Instant};

    struct GatedIosurfaceCtx {
        surface: *mut c_void,
        refs: AtomicUsize,
        live_counter: Arc<AtomicIsize>,
        _permit: OwnedFramePermit,
    }
    unsafe extern "C" fn gated_retain(ctx: *mut c_void) {
        // SAFETY: `ctx` is a live `GatedIosurfaceCtx`.
        let st = unsafe { &*(ctx as *const GatedIosurfaceCtx) };
        st.refs.fetch_add(1, Ordering::Relaxed);
        st.live_counter.fetch_add(1, Ordering::Relaxed);
        // SAFETY: `st.surface` is a live `IOSurfaceRef`.
        unsafe { CFRetain(st.surface.cast()) };
    }
    unsafe extern "C" fn gated_release(ctx: *mut c_void) {
        // SAFETY: `ctx` is a live `GatedIosurfaceCtx`.
        let st = unsafe { &*(ctx as *const GatedIosurfaceCtx) };
        st.live_counter.fetch_sub(1, Ordering::AcqRel);
        // SAFETY: paired with initial creation or `gated_retain`.
        unsafe { CFRelease(st.surface.cast()) };
        if st.refs.fetch_sub(1, Ordering::Release) == 1 {
            fence(Ordering::Acquire);
            // SAFETY: last ref dropped; dropping `GatedIosurfaceCtx` releases `OwnedFramePermit`.
            drop(unsafe { Box::from_raw(ctx as *mut GatedIosurfaceCtx) });
        }
    }

    let gate = Arc::new(FrameBackpressureGate::new(3));
    let live_refs = Arc::new(AtomicIsize::new(0));
    let make_gated_lease = |seq: u64, permit: OwnedFramePermit| -> ExternalFrameLease {
        let base = create_iosurface_quadrant_lease(
            64, 64, FramePixelFormat::Nv12, seq, Arc::new(AtomicIsize::new(0)),
        );
        let mut frame = *base.frame();
        let surf = frame.raw_handle as usize as *mut c_void;
        // SAFETY: retain `IOSurfaceRef` for `GatedIosurfaceCtx` before dropping `base`.
        unsafe { CFRetain(surf.cast()) };
        live_refs.fetch_add(1, Ordering::Relaxed);
        let ctx = Box::into_raw(Box::new(GatedIosurfaceCtx {
            surface: surf,
            refs: AtomicUsize::new(1),
            live_counter: Arc::clone(&live_refs),
            _permit: permit,
        })) as *mut c_void;
        frame.flags = NV_FRAME_FLAG_GPU_BACKED;
        frame.lease_ctx = ctx;
        frame.retain_fn = Some(gated_retain);
        frame.release_fn = Some(gated_release);
        frame.map_cpu_fn = None;
        frame.unmap_cpu_fn = None;
        drop(base);
        // SAFETY: transfers 1 live ref on `GatedIosurfaceCtx` + `IOSurfaceRef`.
        unsafe { ExternalFrameLease::from_raw_owned(frame) }.expect("valid gated lease")
    };

    let cfg = GpuSurfaceConfig {
        width: 64,
        height: 64,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    };
    let mut sw = MetalSwapchain::new_offscreen(cfg).expect("MetalSwapchain");
    let tex_id = ExternalTextureId::new(98);

    // 3-frame async burst saturating `FrameBackpressureGate::new(3)` with ZERO UI polling!
    for seq in 1..=3u64 {
        let permit = gate.try_acquire_owned().expect("permit available for burst frame");
        let lease = make_gated_lease(seq, permit);
        let retired_batch = {
            let mut caches = sw.renderer.caches.borrow_mut();
            caches.external_textures.sync_gpu_frame(seq, 0);
            caches.external_textures.begin_frame();
            let dc = sw.inner.direct_context_mut();
            let tag = caches.sync_gpu_context(Some(dc));
            assert!(caches.external_textures.resolve_texture(tex_id, lease, tag, true, false, Some(dc)).is_some());
            caches.external_textures.drain_retired_for_commit()
        };
        // Push retired leases onto a real committed MTLCommandBuffer completion handler.
        sw.inner
            .commit_retired_on_gpu_for_test(retired_batch)
            .expect("commit Metal completion handler");
    }

    // Do NOT call any poll / render / finish_gpu_frame method on `sw`!
    // Metal's `addCompletedHandler` thread MUST release frames 1 & 2 asynchronously so frame 4
    // acquires a permit without deadlock.
    let deadline = Instant::now() + Duration::from_secs(3);
    let permit4 = loop {
        if let Some(p) = gate.try_acquire_owned() {
            break p;
        }
        assert!(
            Instant::now() < deadline,
            "FrameBackpressureGate deadlocked: Metal addCompletedHandler failed to release retired leases (in_flight={}, live_refs={})",
            gate.in_flight(),
            live_refs.load(Ordering::Acquire),
        );
        std::thread::sleep(Duration::from_millis(2));
    };
    drop(permit4);
    // Wait briefly for both retired frames (1 and 2) to complete -> only active frame 3 remains!
    let deadline2 = Instant::now() + Duration::from_secs(3);
    while live_refs.load(Ordering::Acquire) > 1 && Instant::now() < deadline2 {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        live_refs.load(Ordering::Acquire),
        1,
        "frames 1 & 2 must be dropped by Metal addCompletedHandler with only active frame 3 remaining"
    );
    assert_eq!(gate.in_flight(), 1);

    drop(sw);
    assert_eq!(live_refs.load(Ordering::Acquire), 0);
    assert_eq!(gate.in_flight(), 0);
}

