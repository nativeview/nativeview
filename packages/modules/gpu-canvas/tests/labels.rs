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
