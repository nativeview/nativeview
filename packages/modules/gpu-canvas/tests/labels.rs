use nativeview_gpu_canvas::{
    Camera2D, ColorRgba32, GlyphAtlas, GlyphRasterizer, GpuScene2D, LabelAnchor, LabelInstance,
    LabelPlacementConfig, LodPolicy, PrimitiveId, RasterizedGlyph,
};

#[test]
fn greedy_label_placement_is_priority_ordered_and_strictly_non_overlapping() {
    let mut scene = GpuScene2D::new(Camera2D::new([640.0, 480.0]));
    scene.set_lod(LodPolicy {
        label_zoom_threshold: 0.5,
        ..LodPolicy::default()
    });
    scene.set_label_config(LabelPlacementConfig {
        max_labels: 64,
        padding_px: 6.0,
        cell_size_px: 48.0,
        always_show_priority: 500,
    });

    // Two overlapping labels at the exact same world anchor: higher priority (selected) MUST win.
    scene.push_label(
        LabelInstance::new(
            PrimitiveId(1),
            [0.0, 0.0],
            "Low Priority",
            14.0,
            ColorRgba32::WHITE,
        )
        .with_priority(10),
    );
    scene.push_label(
        LabelInstance::new(
            PrimitiveId(2),
            [0.0, 0.0],
            "Selected Node",
            14.0,
            ColorRgba32::WHITE,
        )
        .with_priority(1000),
    );
    // Slightly offset label still colliding within 6px padding MUST be skipped.
    scene.push_label(
        LabelInstance::new(
            PrimitiveId(3),
            [12.0, 4.0],
            "Colliding",
            14.0,
            ColorRgba32::WHITE,
        )
        .with_priority(500),
    );
    // Distant non-overlapping label MUST be accepted.
    scene.push_label(
        LabelInstance::new(
            PrimitiveId(4),
            [180.0, 90.0],
            "Neighbor",
            14.0,
            ColorRgba32::WHITE,
        )
        .with_priority(1),
    );

    let placed_count = scene.layout_labels();
    assert_eq!(placed_count, 2);
    let ids: Vec<u32> = scene.placed_labels().iter().map(|p| p.id.0).collect();
    assert_eq!(ids, vec![2, 4]);
    assert!(!scene.glyph_quads().is_empty());

    // Verify pairwise separation including padding.
    let placed = scene.placed_labels();
    for i in 0..placed.len() {
        for j in (i + 1)..placed.len() {
            assert!(
                !placed[i].screen_rect.expand(6.0).intersects(placed[j].screen_rect),
                "placed labels {i} and {j} overlap"
            );
        }
    }
}

#[test]
fn utf8_umlauts_symbols_pack_into_growing_sdf_atlas_deterministically() {
    let mut atlas = GlyphAtlas::new(64, 64);
    let text = "§ 123 — ÄÖÜäöüß €°•… (Alpha-9)";
    let dims = atlas.measure_text_builtin(text, 16.0);
    assert!(dims[0] > 100.0 && (dims[1] - 16.0).abs() < 1e-4);
    assert!(atlas.width() >= 128, "small 64x64 atlas should grow to fit all glyphs");

    // Re-measuring the same string must NOT mutate atlas generation.
    let gen_after_first = atlas.generation();
    let dims2 = atlas.measure_text_builtin(text, 16.0);
    assert_eq!(dims, dims2);
    assert_eq!(atlas.generation(), gen_after_first);

    // Every non-space glyph must have valid normalized UVs and SDF interior + exterior pixels.
    for ch in ['§', 'ä', 'ö', 'ü', 'ß', 'Ä', 'Ö', 'Ü', '€', 'A', '9'] {
        let m = atlas.get(ch).expect("glyph cached");
        assert!(m.is_sdf);
        assert!(m.uv_min[0] < m.uv_max[0] && m.uv_min[1] < m.uv_max[1]);
        assert!(m.uv_max[0] <= 1.0 && m.uv_max[1] <= 1.0);
    }

    let has_inside = atlas.pixels().iter().any(|&v| v > 180);
    let has_outside = atlas.pixels().iter().any(|&v| v < 80);
    assert!(has_inside && has_outside, "SDF atlas must contain signed distance gradient");
}

#[test]
fn ten_thousand_labels_respect_lod_zoom_gate_always_show_priority_and_budget() {
    let mut cam = Camera2D::new([1280.0, 720.0]);
    cam.zoom = 0.25; // Zoomed out below default LodPolicy::label_zoom_threshold (0.75).
    let mut scene = GpuScene2D::new(cam);
    scene.set_label_config(LabelPlacementConfig {
        max_labels: 120,
        padding_px: 4.0,
        cell_size_px: 64.0,
        always_show_priority: 500,
    });

    // 10,000 labels spread across a 100x100 world grid; one selected high-priority label at center.
    for gy in 0..100u32 {
        for gx in 0..100u32 {
            let id = gy * 100 + gx;
            let x = (gx as f32 - 50.0) * 60.0;
            let y = (gy as f32 - 50.0) * 40.0;
            let prio = if id == 5050 { 1000 } else { (id % 50) as i32 };
            scene.push_label(
                LabelInstance::new(
                    PrimitiveId(id),
                    [x, y],
                    format!("N{id}"),
                    12.0,
                    ColorRgba32::WHITE,
                )
                .with_priority(prio),
            );
        }
    }

    // Zoomed out (0.25 < 0.75): ONLY the selected `always_show_priority` label renders!
    let count_zoomed_out = scene.layout_labels();
    assert_eq!(count_zoomed_out, 1);
    assert_eq!(scene.placed_labels()[0].id, PrimitiveId(5050));

    // Zoom in above threshold (1.5 >= 0.75): greedy placement caps strictly at `max_labels` (120)
    // and guarantees ZERO screen-space overlaps among all placed labels.
    let mut cam_in = *scene.camera();
    cam_in.zoom = 1.5;
    scene.set_camera(cam_in);
    assert!(scene.ensure_label_layout());
    assert!(!scene.ensure_label_layout(), "second ensure_label_layout is a no-op");

    let placed = scene.placed_labels();
    assert!(!placed.is_empty() && placed.len() <= 120);
    assert_eq!(placed[0].id, PrimitiveId(5050), "highest priority label places first");
    for i in 0..placed.len() {
        for j in (i + 1)..placed.len() {
            assert!(
                !placed[i].screen_rect.expand(3.99).intersects(placed[j].screen_rect),
                "overlap between placed[{i}] and placed[{j}]"
            );
        }
    }
}

#[test]
fn pluggable_bitmap_rasterizer_produces_non_sdf_quads() {
    struct SolidBlockFont;
    impl GlyphRasterizer for SolidBlockFont {
        fn native_line_height(&self) -> f32 {
            16.0
        }
        fn rasterize(&self, _ch: char) -> RasterizedGlyph {
            RasterizedGlyph {
                width: 8,
                height: 12,
                bearing_x: 0.0,
                bearing_y: 2.0,
                advance: 10.0,
                is_sdf: false,
                sdf_spread: 0.0,
                pixels: vec![255u8; 8 * 12],
            }
        }
    }

    let mut scene = GpuScene2D::new(Camera2D::new([400.0, 300.0]));
    scene.push_label(
        LabelInstance::new(PrimitiveId(7), [0.0, 0.0], "ABC", 16.0, ColorRgba32::WHITE)
            .with_anchor(LabelAnchor::Below {
                offset_world: 5.0,
                offset_px: 2.0,
            }),
    );
    let n = scene.layout_labels_with(&SolidBlockFont);
    assert_eq!(n, 1);
    assert_eq!(scene.glyph_quads().len(), 3);
    assert!(scene.glyph_quads().iter().all(|q| q.sdf_params[0] == 0.0));
}

#[cfg(feature = "graph-layout")]
#[test]
fn graph_layout_bridge_uploads_overview_and_focus_labels() {
    use nativeview_gpu_canvas::bridge::graph_layout::{
        upload_focus_layout_with_labels, upload_overview_layout_with_labels, FocusStyle,
        OverviewStyle,
    };
    use nativeview_graph_layout::{
        focus, overview, Adjacency, EdgeKind, FocusParams, Forest, Graph, OverviewParams,
    };

    let mut g = Graph::with_capacity(4, 3);
    let root = g.add_node(None);
    let a = g.add_node(Some(root));
    let b = g.add_node(Some(root));
    g.add_edge(a, b, EdgeKind::new(1));

    let forest = Forest::new(&g);
    let ov = overview(&g, &forest, &OverviewParams::default());
    let names = ["Cluster", "Alpha", "Beta"];

    let mut scene = GpuScene2D::default();
    upload_overview_layout_with_labels(
        &mut scene,
        &g,
        &forest,
        &ov,
        None,
        &OverviewStyle::default(),
        Some(&names),
    );
    assert_eq!(scene.labels().len(), 3);
    assert_eq!(scene.labels()[0].priority, 100);
    assert_eq!(scene.labels()[1].priority, 0);

    let adj = Adjacency::new(&g);
    let fl = focus(&adj, a, &FocusParams::default(), |_, _| true);
    upload_focus_layout_with_labels(&mut scene, &fl, &FocusStyle::default(), Some(&names));
    assert_eq!(scene.labels().len(), fl.nodes.len());
    assert!(scene.labels().iter().any(|l| l.text == "Alpha" && l.priority == 1000));
}

#[cfg(all(feature = "wgpu-renderer", not(target_arch = "wasm32")))]
#[test]
fn wgpu_renders_sdf_glyph_labels_offscreen_and_pans_in_o1_without_reupload() {
    use nativeview_gpu_canvas::{GpuCanvasRenderer, RendererConfig};

    let instance = wgpu::Instance::default();
    let Some(adapter) = futures_lite::future::block_on(instance.request_adapter(
        &wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        },
    ))
    .ok() else {
        return;
    };

    let (device, queue) = futures_lite::future::block_on(
        adapter.request_device(&wgpu::DeviceDescriptor::default()),
    )
    .expect("request wgpu device");

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = GpuCanvasRenderer::new(&device, RendererConfig::new(format));

    let width = 256u32;
    let height = 128u32;
    let mut scene = GpuScene2D::new(Camera2D::new([width as f32, height as f32]));
    scene.push_label(LabelInstance::new(
        PrimitiveId(42),
        [0.0, 0.0],
        "§88ÄÖ",
        24.0,
        ColorRgba32::new(1.0, 1.0, 0.0, 1.0),
    ));
    assert_eq!(scene.layout_labels(), 1);
    assert_eq!(scene.glyph_quads().len(), 5);

    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen_labels_test"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

    let bytes_per_row = width * 4; // 1024 (256-byte aligned)
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("labels_readback"),
        size: u64::from(bytes_per_row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let render_once = |renderer: &mut GpuCanvasRenderer, scene: &GpuScene2D| {
        let stats = renderer.sync(&device, &queue, scene);
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("labels_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.render(&mut pass);
        }
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().expect("mapped readback").to_vec();
        readback.unmap();
        (data, stats)
    };

    let (pixels1, stats1) = render_once(&mut renderer, &scene);
    assert_eq!(stats1.glyph_count, 5);
    assert!(stats1.glyphs_uploaded);
    assert!(stats1.atlas_uploaded);

    // Count bright yellow glyph pixels and compute their horizontal centroid (should be near x=128).
    let centroid = |buf: &[u8]| -> (usize, f32) {
        let mut count = 0usize;
        let mut sum_x = 0.0f32;
        for y in 0..height {
            for x in 0..width {
                let idx = ((y * width + x) * 4) as usize;
                if buf[idx] > 200 && buf[idx + 1] > 200 && buf[idx + 2] < 40 {
                    count += 1;
                    sum_x += x as f32;
                }
            }
        }
        (count, if count > 0 { sum_x / (count as f32) } else { 0.0 })
    };

    let (lit1, cx1) = centroid(&pixels1);
    assert!(lit1 > 200, "expected >200 lit glyph pixels, got {lit1}");
    assert!((cx1 - 128.0).abs() < 8.0, "expected centered label near x=128, got {cx1}");

    // Pure camera pan (+40px X): glyphs MUST shift +40px on GPU with ZERO buffer/atlas re-upload!
    scene.pan_by_screen([40.0, 0.0]);
    let (pixels2, stats2) = render_once(&mut renderer, &scene);
    assert!(!stats2.geometry_uploaded);
    assert!(!stats2.glyphs_uploaded);
    assert!(!stats2.atlas_uploaded);

    let (lit2, cx2) = centroid(&pixels2);
    assert!(lit2 > 200, "expected >200 lit glyph pixels after pan, got {lit2}");
    assert!(
        ((cx2 - cx1) - 40.0).abs() < 2.0,
        "expected glyph centroid shift of +40px, got {} -> {}",
        cx1,
        cx2
    );
}
