use super::*;

#[test]
fn external_texture_cpu_nv12_rotation_mirror_clip_overlay_and_bypasses_picture_cache() {
    let (store, backend, hub) = build_scene_with_ext_node_and_overlay(7, 2, 0, 0, 24.0);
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

    // Verify horizontal mirror (Always = 2) flips TL <-> TR.
    let (store_m, backend_m, hub_m) = build_scene_with_ext_node_and_overlay(8, 2, 2, 0, 0.0);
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

    // Verify 90° CW quarter turn (mode 2 = Some(1)) rotates TL(Red) -> TR and BL(Blue) -> TL.
    let (store_r, backend_r, hub_r) = build_scene_with_ext_node_and_overlay(9, 2, 0, 2, 0.0);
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

#[test]
fn external_texture_non_square_rotation_90_and_270_with_cover_and_contain() {
    let clear = ColorRgba::rgb(10, 20, 30);
    // 160x80 landscape frame rotated 90° CW becomes 80x160 portrait -> Contain leaves 40px sidebars.
    let (store_c90, backend_c90, hub_c90) = build_scene_with_ext_node_and_overlay(20, 1, 0, 2, 0.0);
    hub_c90.publish(
        ExternalTextureId::new(20),
        make_cpu_bgra_quadrant_frame(160, 80, 1, 0, false),
    );
    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let (scene, reg) = backend_c90.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store_c90, reg)))
        .expect("render");
    let mut buf = PixelBuffer::new(160, 160);
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // Left/right letterbox margins must be untouched clear color.
    assert_eq!(buf.get_rgb(10, 80), Some((10, 20, 30)), "90° Contain left margin");
    assert_eq!(buf.get_rgb(150, 80), Some((10, 20, 30)), "90° Contain right margin");
    // Inside x=[40..120], 90° CW puts BL(Blue) at top-left (60, 40) and TL(Red) at top-right (100, 40).
    assert_rgb_close(buf.get_rgb(60, 40).expect("90° TL"), QUAD_BL, 4, "90° Contain BL->TL");
    assert_rgb_close(buf.get_rgb(100, 40).expect("90° TR"), QUAD_TL, 4, "90° Contain TL->TR");

    // 160x80 rotated 270° CW (mode 4 = Some(3)) with Cover (fit_code = 0) fills full 160x160.
    let (store_v270, backend_v270, hub_v270) =
        build_scene_with_ext_node_and_overlay(21, 0, 0, 4, 0.0);
    hub_v270.publish(
        ExternalTextureId::new(21),
        make_cpu_bgra_quadrant_frame(160, 80, 1, 0, false),
    );
    let (scene, reg) = backend_v270.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store_v270, reg)))
        .expect("render");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // 270° CW puts TR(Green) on left and BR(White) on right near center band, filling x=10 and x=150.
    assert_rgb_close(buf.get_rgb(10, 40).expect("270° Cover left"), QUAD_TR, 4, "270° Cover left");
    assert_rgb_close(buf.get_rgb(150, 40).expect("270° Cover right"), QUAD_BR, 4, "270° Cover right");
}

#[test]
fn external_texture_mirror_modes_and_orientation_override() {
    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let mut buf = PixelBuffer::new(160, 160);
    // `frame.is_mirrored() == true` across Auto (0), Never (1), Always (2).
    for (mode, exp_tl, exp_tr, label) in [
        (0u8, QUAD_TR, QUAD_TL, "Auto+mirrored"),
        (1u8, QUAD_TL, QUAD_TR, "Never+mirrored"),
        (2u8, QUAD_TR, QUAD_TL, "Always+mirrored (no XOR cancel)"),
    ] {
        let (store, backend, hub) = build_scene_with_ext_node_and_overlay(30 + u32::from(mode), 2, mode, 0, 0.0);
        hub.publish(
            ExternalTextureId::new(30 + u64::from(mode)),
            make_cpu_bgra_quadrant_frame(64, 64, 1, 0, true),
        );
        let (scene, reg) = backend.scene_paint_parts();
        cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
            .expect("render");
        cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
        assert_rgb_close(buf.get_rgb(40, 40).expect("TL"), exp_tl, 4, &format!("{label} TL"));
        assert_rgb_close(buf.get_rgb(120, 40).expect("TR"), exp_tr, 4, &format!("{label} TR"));
    }

    // Explicit Portrait lock (`Some(0)`, mode 1) overrides `frame.rotation_deg == 90`, while Auto (mode 0) follows it.
    let (store_auto, backend_auto, hub_auto) = build_scene_with_ext_node_and_overlay(35, 2, 0, 0, 0.0);
    hub_auto.publish(ExternalTextureId::new(35), make_cpu_bgra_quadrant_frame(64, 64, 1, 90, false));
    let (scene, reg) = backend_auto.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store_auto, reg)))
        .expect("render auto rot");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("auto rot90 TL"), QUAD_BL, 4, "Auto follows frame rotation 90°");

    let (store_lock, backend_lock, hub_lock) = build_scene_with_ext_node_and_overlay(36, 2, 0, 1, 0.0);
    hub_lock.publish(ExternalTextureId::new(36), make_cpu_bgra_quadrant_frame(64, 64, 1, 90, false));
    let (scene, reg) = backend_lock.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store_lock, reg)))
        .expect("render portrait lock");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("lock0 TL"), QUAD_TL, 4, "Explicit Portrait lock overrides rotation");
}

#[test]
fn external_texture_visual_opacity_odd_nv12_3x3_and_rec709_limited() {
    // 1. Visual::opacity(0.5) blends external texture over solid clear background.
    let (mut store, mut backend, hub) = build_scene_with_ext_node_and_overlay(40, 2, 0, 0, 0.0);
    let preview = store.children(NodeId::ROOT)[0];
    let mut tx = store.tx();
    tx.edit::<Visual>(preview).opacity(0.5);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("commit opacity");
    hub.publish(ExternalTextureId::new(40), make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false));

    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let (scene, reg) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::rgb(20, 40, 60), Some((&store, reg)))
        .expect("render opacity");
    let mut buf = PixelBuffer::new(160, 160);
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // 0.5 * QUAD_TL(230,35,35) + 0.5 * (20,40,60) = (125, 38, 48).
    assert_rgb_close(buf.get_rgb(40, 40).expect("opacity TL"), (125, 38, 48), 5, "Visual::opacity(0.5)");

    // 2. Odd 3x3 NV12 dimensions decode cleanly without OOB.
    let (store_odd, backend_odd, hub_odd) = build_scene_with_ext_node_and_overlay(41, 2, 0, 0, 0.0);
    hub_odd.publish(ExternalTextureId::new(41), make_cpu_nv12_quadrant_frame(3, 3, 1));
    let (scene, reg) = backend_odd.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store_odd, reg)))
        .expect("render 3x3 NV12");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(10, 10).expect("3x3 TL"), QUAD_TL, 8, "3x3 odd NV12 TL");
    assert_rgb_close(buf.get_rgb(150, 150).expect("3x3 BR"), QUAD_BR, 8, "3x3 odd NV12 BR");

    // 3. Rec.709 limited-range (video range) NV12 CPU decoding.
    let (w, h) = (64u32, 64u32);
    let y_len = (w * h) as usize;
    let uv_stride = w;
    let mut data = vec![0u8; y_len + (uv_stride * (h / 2)) as usize];
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = quadrant_rgb(x, y, w, h);
            let (luma, _, _) = rgb_to_rec709_limited_yuv(r, g, b);
            data[(y * w + x) as usize] = luma;
        }
    }
    for cy in 0..(h / 2) {
        for cx in 0..(w / 2) {
            let (r, g, b) = quadrant_rgb(cx * 2, cy * 2, w, h);
            let (_, cb, cr) = rgb_to_rec709_limited_yuv(r, g, b);
            let idx = y_len + (cy * uv_stride + cx * 2) as usize;
            data[idx] = cb;
            data[idx + 1] = cr;
        }
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane { offset: 0, stride_bytes: w, pixel_stride: 1, _pad: 0 };
    planes[1] = NvFramePlane { offset: y_len as u32, stride_bytes: uv_stride, pixel_stride: 2, _pad: 0 };
    let rec709 = ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Nv12,
            color_space: FrameColorSpace::Rec709,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Video,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(1),
            timestamp_ns: 1,
            frame_seq: 1,
            planes,
        },
        data.into_boxed_slice(),
    )
    .expect("valid Rec.709 video-range NV12 lease");
    let (store_709, backend_709, hub_709) = build_scene_with_ext_node_and_overlay(42, 2, 0, 0, 0.0);
    hub_709.publish(ExternalTextureId::new(42), rec709);
    let (scene, reg) = backend_709.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store_709, reg)))
        .expect("render Rec.709 limited");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("709 TL"), QUAD_TL, 5, "Rec.709 limited TL");
    assert_rgb_close(buf.get_rgb(120, 40).expect("709 TR"), QUAD_TR, 5, "Rec.709 limited TR");
    assert_rgb_close(buf.get_rgb(40, 120).expect("709 BL"), QUAD_BL, 5, "Rec.709 limited BL");
}

#[test]
fn external_texture_coexists_with_paint_plugin_and_evicts_on_remove_or_unseen_sweep() {
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "nv.test.ext_badge_paint", storage = "sparse", flags = "publish")]
    struct BadgePaintTable {
        #[effect(realize, paint)]
        #[default(false)]
        enabled: bool,
    }

    struct BadgePaintSystem;
    impl crate::CompositorTableSystem for BadgePaintSystem {
        fn slot(&self) -> TableSlot {
            BadgePaintTable::slot()
        }
    }
    impl SkiaTableSystem for BadgePaintSystem {
        fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
            if !store.try_row::<BadgePaintTable>(node).is_some_and(|r| r.enabled()) {
                return false;
            }
            crate::table_system::fill_test_rect(
                target,
                (0.0, 0.0, 24.0, 24.0),
                ColorRgba::rgb(250, 220, 10),
            );
            true
        }
    }

    let (mut store, mut backend, hub) = build_scene_with_ext_node_and_overlay(50, 2, 0, 0, 0.0);
    backend.register_table_system(BadgePaintSystem);
    let preview = store.children(NodeId::ROOT)[0];
    let mut tx = store.tx();
    tx.edit::<BadgePaintTable>(preview).enabled(true);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("commit dual plugin");
    hub.publish(ExternalTextureId::new(50), make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false));

    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let (scene, reg) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, reg)))
        .expect("render dual plugin");
    let mut buf = PixelBuffer::new(160, 160);
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    // Top-left (10,10) painted by BadgePaintSystem; (120,40) painted by TestExtSystem!
    assert_eq!(buf.get_rgb(10, 10), Some((250, 220, 10)), "paint() plugin must not be skipped");
    assert_rgb_close(buf.get_rgb(120, 40).expect("ext TR"), QUAD_TR, 4, "external texture painted");

    // Remove from hub -> next render sees `acquire_latest == None` and leaves background clear.
    let tex = ExternalTextureId::new(50);
    assert!(hub.remove(tex));
    let (scene, reg) = backend.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::rgb(5, 6, 7), Some((&store, reg)))
        .expect("render after remove");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(120, 40), Some((5, 6, 7)), "removed stream must not draw stale frame");

    // Non-Metal cache lifecycle verification: insert, evict_texture, and 2-frame sweep_unseen.
    let mut cache = ExternalTextureCache::new();
    let resolve_cpu = |c: &mut ExternalTextureCache, id: ExternalTextureId, seq: u64| {
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        return c.resolve_texture(id, make_cpu_bgra_quadrant_frame(8, 8, seq, 0, false), 0, true, false, None);
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        return c.resolve_texture(id, make_cpu_bgra_quadrant_frame(8, 8, seq, 0, false), 0, true, false);
    };
    cache.begin_frame();
    assert!(resolve_cpu(&mut cache, tex, 1).is_some());
    assert_eq!(cache.entries_len(), 1);
    assert!(cache.has_texture(tex));
    cache.evict_texture(tex);
    assert_eq!(cache.entries_len(), 0, "evict_texture must remove cached entry immediately");

    // Re-insert and verify 2-frame unseen sweep evicts the unrendered entry.
    cache.begin_frame();
    assert!(resolve_cpu(&mut cache, tex, 2).is_some());
    assert_eq!(cache.entries_len(), 1);
    cache.begin_frame();
    cache.sweep_unseen();
    assert_eq!(cache.entries_len(), 1, "1 unseen frame is tolerated");
    cache.begin_frame();
    cache.sweep_unseen();
    assert_eq!(cache.entries_len(), 0, "2 unseen frames must sweep cached entry");
}

#[test]
fn external_texture_combined_rotation_and_mirroring_and_lru_cap() {
    let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu");
    let mut buf = PixelBuffer::new(160, 160);

    // 90° CW (`mode = 2` -> `Some(1)`) + Always mirror (`mode = 2`):
    // Canvas applies scale(-1, 1) BEFORE rotate(+90°):
    //   source TL(Red, -,-) -> rot90 (+,-) -> mirror (-,-) => stays TL!
    //   source BL(Blue, -,+) -> rot90 (-,-) -> mirror (+,-) => lands at TR!
    //   source TR(Green, +,-) -> rot90 (+,+) -> mirror (-,+) => lands at BL!
    let (s90, b90, h90) = build_scene_with_ext_node_and_overlay(60, 2, 2, 2, 0.0);
    h90.publish(ExternalTextureId::new(60), make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false));
    let (scene, reg) = b90.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&s90, reg)))
        .expect("render 90+mirror");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("90+m TL"), QUAD_TL, 4, "90°+mirror TL=Red");
    assert_rgb_close(buf.get_rgb(120, 40).expect("90+m TR"), QUAD_BL, 4, "90°+mirror TR=Blue");
    assert_rgb_close(buf.get_rgb(40, 120).expect("90+m BL"), QUAD_TR, 4, "90°+mirror BL=Green");

    // 270° CW (`mode = 4` -> `Some(3)`) + Always mirror (`mode = 2`):
    //   source BR(White, +,+) -> rot270 (+,-) -> mirror (-,-) => lands at TL!
    //   source TR(Green, +,-) -> rot270 (-,-) -> mirror (+,-) => lands at TR!
    //   source BL(Blue, -,+) -> rot270 (+,+) -> mirror (-,+) => lands at BL!
    let (s270, b270, h270) = build_scene_with_ext_node_and_overlay(61, 2, 2, 4, 0.0);
    h270.publish(ExternalTextureId::new(61), make_cpu_bgra_quadrant_frame(64, 64, 1, 0, false));
    let (scene, reg) = b270.scene_paint_parts();
    cpu.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&s270, reg)))
        .expect("render 270+mirror");
    cpu.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_rgb_close(buf.get_rgb(40, 40).expect("270+m TL"), QUAD_BR, 4, "270°+mirror TL=White");
    assert_rgb_close(buf.get_rgb(120, 40).expect("270+m TR"), QUAD_TR, 4, "270°+mirror TR=Green");
    assert_rgb_close(buf.get_rgb(40, 120).expect("270+m BL"), QUAD_BL, 4, "270°+mirror BL=Blue");

    // Verify true LRU eviction at MAX_EXTERNAL_TEXTURES = 32 (not FIFO!).
    let mut cache = ExternalTextureCache::new();
    cache.begin_frame();
    let resolve_cpu = |c: &mut ExternalTextureCache, id: ExternalTextureId, seq: u64| {
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        return c.resolve_texture(id, make_cpu_bgra_quadrant_frame(4, 4, seq, 0, false), 0, true, false, None);
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        return c.resolve_texture(id, make_cpu_bgra_quadrant_frame(4, 4, seq, 0, false), 0, true, false);
    };
    for i in 1..=32u64 {
        assert!(resolve_cpu(&mut cache, ExternalTextureId::new(i), 1).is_some());
    }
    assert_eq!(cache.entries_len(), 32);
    // Touch id=1 so id=2 becomes the least-recently-used entry.
    assert!(resolve_cpu(&mut cache, ExternalTextureId::new(1), 1).is_some());
    // Insert id=33 -> MUST evict id=2 (LRU), keeping id=1!
    assert!(resolve_cpu(&mut cache, ExternalTextureId::new(33), 1).is_some());
    assert_eq!(cache.entries_len(), 32);
    assert!(cache.has_texture(ExternalTextureId::new(1)), "recently touched id=1 must survive LRU eviction");
    assert!(!cache.has_texture(ExternalTextureId::new(2)), "least-recently-used id=2 must be evicted");
    assert!(cache.has_texture(ExternalTextureId::new(33)));
}


#[test]
fn external_texture_downscale_resampling_auto_vs_nearest_vs_linear() {
    // High-frequency 1-px vertical stripe / checkerboard texture (128x128) alternating pure
    // black (0) and pure white (255), downscaled 4x into a 32x32 destination box.
    // - `Auto` (MipmapMode::Linear) anti-aliases to mid-gray (~128).
    // - `Nearest` aliases directly to extreme 0 or 255 pixels (zero mid-gray averaging).
    let (src_w, src_h) = (128u32, 128u32);
    let mut bgra = vec![0u8; (src_w * src_h * 4) as usize];
    for y in 0..src_h {
        for x in 0..src_w {
            let v = if ((x + y) & 1) == 0 { 255u8 } else { 0u8 };
            let off = ((y * src_w + x) * 4) as usize;
            bgra[off] = v;
            bgra[off + 1] = v;
            bgra[off + 2] = v;
            bgra[off + 3] = 255;
        }
    }

    let render_with_mode = |mode_code: u8| -> PixelBuffer {
        let mut backend = SkiaBackend::new();
        let hub = Arc::new(ExternalFrameHub::new());
        backend.register_table_system(TestExtSystem);
        let _handle =
            backend.register_external_frame_source(Arc::clone(&hub) as Arc<dyn ExternalFrameSource>);

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        tx.edit::<Layout>(node)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        tx.edit::<TestExtSurface>(node)
            .stream_id(77)
            .fit_code(2) // Fill
            .sampling_code(mode_code);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 32.0,
                height: 32.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit");

        let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
        planes[0] = NvFramePlane {
            offset: 0,
            stride_bytes: src_w * 4,
            pixel_stride: 4,
            _pad: 0,
        };
        let lease = ExternalFrameLease::from_cpu_buffer(
            CpuFrameDesc {
                width: src_w,
                height: src_h,
                pixel_format: FramePixelFormat::Bgra8,
                color_space: FrameColorSpace::Srgb,
                color_range: FrameColorRange::Full,
                transfer: FrameTransfer::Srgb,
                rotation_deg: 0,
                mirrored: false,
                source_id: FrameSourceId(1),
                timestamp_ns: 1,
                frame_seq: 1,
                planes,
            },
            bgra.clone().into_boxed_slice(),
        )
        .expect("checkerboard lease");
        hub.publish(ExternalTextureId::new(77), lease);

        let mut surface = CpuSkiaSurface::new(32, 32).expect("cpu surface");
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(
                scene,
                1.0,
                ColorRgba::rgb(0, 0, 0),
                Some((&store, reg)),
            )
            .expect("render");
        let mut buf = PixelBuffer::new(32, 32);
        surface.copy_to_pixel_buffer(&mut buf).expect("readback");
        buf
    };

    let auto_buf = render_with_mode(0);
    let nearest_buf = render_with_mode(1);
    let linear_buf = render_with_mode(2);

    // Interior sample: Auto with mipmaps averages the 1px checkerboard to mid-gray (~127).
    let auto_mid = auto_buf.get_rgb(16, 16).expect("auto px");
    assert!(
        (100..=155).contains(&auto_mid.0)
            && (100..=155).contains(&auto_mid.1)
            && (100..=155).contains(&auto_mid.2),
        "Auto downscale of 1px checkerboard must anti-alias via mipmaps near ~127, got {auto_mid:?}"
    );

    // Nearest must alias directly to pure black (0) or pure white (255).
    let near_px = nearest_buf.get_rgb(16, 16).expect("nearest px");
    assert!(
        near_px == (0, 0, 0) || near_px == (255, 255, 255),
        "Nearest downscale must pick exact unblended black/white texel, got {near_px:?}"
    );

    // Linear (no mipmaps) must still produce valid pixels and differ from at least one extreme or stay valid.
    let lin_px = linear_buf.get_rgb(16, 16).expect("linear px");
    assert_eq!(lin_px.0, lin_px.1);
    assert_eq!(lin_px.1, lin_px.2);
}
