//! Pixel-parity verification between Skia software (`draw_inspector_overlays`) and real native
//! Skia `--features skia` (`GpuSurface::new_cpu` + `render_scene_cached_with_overlays`).
//!
//! Verifies identical margin (amber), border (yellow), padding (emerald), content (sky blue),
//! and paint-flash RGBA overlay rendering across both pipelines on a `margin: auto` card.

#![cfg(feature = "skia")]

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::raster::{draw_inspector_overlays, PixelBuffer};
use nve_backend_skia::{
    FrameDebugOverlays, GpuSurface, GpuSurfaceBackend, InspectorFlags, SkiaBackend,
};
use nve_engine::{StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{DebugId, FlexDirection, Layout, Position, Visual};

fn rgb_l1(a: (u8, u8, u8), b: (u8, u8, u8)) -> i32 {
    (a.0 as i32 - b.0 as i32).abs()
        + (a.1 as i32 - b.1 as i32).abs()
        + (a.2 as i32 - b.2 as i32).abs()
}

#[test]
fn inspector_overlay_software_and_skia_gpu_surface_parity() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    let vp = Viewport {
        width: 400.0,
        height: 240.0,
        scale_factor: 1.0,
    };
    backend.set_viewport(SurfaceId::ROOT, vp);

    let card = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(240.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(20, 24, 34));

        let card = tx.create();
        tx.edit::<DebugId>(card).test_id("parity-card");
        tx.edit::<Layout>(card)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .margin_top(Length::points(40.0))
            .margin_left(Length::AUTO)
            .margin_right(Length::AUTO)
            .padding_top(Length::points(16.0))
            .padding_right(Length::points(16.0))
            .padding_bottom(Length::points(16.0))
            .padding_left(Length::points(16.0))
            .position(Position::Relative);
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(30, 41, 59))
            .border_width(6.0)
            .border_color(Rgba::rgb(71, 85, 105))
            .z_index(Some(2));
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        card
    };

    backend.commit(&store, &changes).expect("initial commit");

    // Baseline frame (inspector OFF).
    let mut sw_off = PixelBuffer::new(400, 240);
    backend.rasterize(&mut sw_off, ColorRgba::BLACK);

    // Enable inspector, pin card, trigger a PaintOnly flash so box-model + flash + SC badges render.
    backend.set_inspector_flags_with_store(&store, InspectorFlags::ALL);
    backend.inspector_set_inspected_node(Some(card));
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).background(Rgba::rgb(32, 43, 61));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("paint flash commit");

    let snap = backend
        .inspector_node_snapshot(&store, card)
        .expect("card snapshot");
    assert_eq!(snap.edges.margin, [40.0, 100.0, 0.0, 100.0]);
    assert_eq!(snap.edges.border, [6.0, 6.0, 6.0, 6.0]);
    assert_eq!(snap.edges.padding, [16.0, 16.0, 16.0, 16.0]);
    assert!(snap.is_real_sc);
    assert_eq!(snap.z_index, Some(nve_backend_skia::ZOrder(2)));

    let _ = backend
        .build_inspector_overlays(&store, 350)
        .expect("overlay list built");

    // 1. Render via pure-Rust software pipeline.
    let mut sw_on = PixelBuffer::new(400, 240);
    backend.rasterize_with_store(&store, &mut sw_on, ColorRgba::BLACK);
    {
        let overlays = backend.inspector_overlays().expect("overlays");
        draw_inspector_overlays(&mut sw_on, 1.0, overlays, backend.text_engine());
    }

    // 2. Render via real Skia `GpuSurface::new_cpu` (`SkiaCanvasRenderer::paint_inspector_overlays`).
    let mut gpu = GpuSurface::new_cpu(400, 240).expect("cpu skia surface");
    let mut gpu_on = PixelBuffer::new(400, 240);
    {
        let (scene, overlays, registry, events) = backend.scene_and_inspector_parts_mut();
        gpu.render_scene_cached_with_overlays(
            scene,
            1.0,
            ColorRgba::BLACK,
            FrameDebugOverlays::inspector(overlays),
            Some((&store, registry, events)),
        )
        .expect("skia render with inspector overlays");
        gpu.copy_to_pixel_buffer(&mut gpu_on).expect("readback");
    }

    // Sample interior points of each box-model band:
    // - Margin left band: x = 50, y = 100 (card border_box starts at x=100, y=40)
    // - Border left band: x = 103, y = 100 (border is [100..106])
    // - Padding left band: x = 114, y = 100 (padding is [106..122])
    // - Content center: x = 200, y = 100 (content is [122..278, 62..138])
    let samples = [
        ("margin (amber)", 50u32, 100u32),
        ("border (yellow)", 103, 100),
        ("padding (emerald)", 114, 100),
        ("content (sky blue)", 200, 100),
    ];
    for (name, x, y) in samples {
        let base = sw_off.get_rgb(x, y).expect("baseline pixel in bounds");
        let sw_px = sw_on.get_rgb(x, y).expect("software pixel in bounds");
        let gpu_px = gpu_on.get_rgb(x, y).expect("gpu pixel in bounds");
        assert!(
            rgb_l1(base, sw_px) > 25,
            "{name} pixel at ({x},{y}) must visibly change from baseline {base:?} -> sw={sw_px:?}"
        );
        assert!(
            rgb_l1(sw_px, gpu_px) <= 6,
            "{name} software {sw_px:?} and Skia GPU {gpu_px:?} must match within tolerance at ({x},{y})"
        );
    }

    // Channel dominance sanity check:
    // Margin (amber) raises R > B; padding (emerald) raises G > R; content (sky) raises B > R.
    let m_px = gpu_on.get_rgb(50, 100).expect("margin pixel in bounds");
    assert!(m_px.0 > m_px.2, "margin amber pixel must be warm: {m_px:?}");
    let p_px = gpu_on.get_rgb(114, 100).expect("padding pixel in bounds");
    assert!(p_px.1 > p_px.0, "padding emerald pixel must be green-dominant: {p_px:?}");
    let c_px = gpu_on.get_rgb(200, 100).expect("content pixel in bounds");
    assert!(c_px.2 > c_px.0, "content sky-blue pixel must be blue-dominant: {c_px:?}");
}
