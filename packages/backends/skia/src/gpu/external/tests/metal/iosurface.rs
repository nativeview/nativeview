use super::*;

#[test]
fn external_texture_metal_bgra8_and_nv12_iosurface_quadrants_clip_overlay_and_cpu_parity() {
    let live_refs = Arc::new(AtomicIsize::new(0));
    let clear = ColorRgba::rgb(12, 16, 24);
    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(42, 2, 0, 0, 24.0);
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
    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(77, 2, 0, 0, 24.0);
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

