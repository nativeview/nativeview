use std::sync::Arc;

use nativeview_backend_tui::{CellMetrics, CellTextMeasurer, RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_gpu_canvas::{
    cpu_rgba_lease, Camera2D, CircleInstance, ColorRgba32, EdgeInstance, GpuScene2D, GpuSurface,
    GpuSurfaceFrameHub, PrimitiveId, RoundedRectInstance,
};
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

use crate::{publish_scene_cpu, GpuCanvasTuiMeasureHook};

fn build_gpu_scene(cols: u16, rows: u16, surface_id: u32) -> (NodeStore, ChangeSet, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        tx.edit::<GpuSurface>(node).surface_id(nativeview_gpu_canvas::GpuSurfaceId(surface_id)).frame_rev(1);
        tx.commit_into(&mut changes);
    }
    (store, changes, node)
}

fn grid_text(backend: &TuiBackend) -> String {
    let g = backend.grid();
    let mut out = String::new();
    for y in 0..g.height() {
        for x in 0..g.width() {
            out.push_str(g.glyph_str(x, y));
        }
        out.push('\n');
    }
    out
}

#[test]
fn paints_placeholder_before_first_frame_then_presents_cpu_scene_and_kitty() {
    let hub = Arc::new(GpuSurfaceFrameHub::new());
    let (store, changes, _) = build_gpu_scene(24, 8, 7);
    let mut backend = TuiBackend::new(24, 8);
    crate::register_on_with_hub(&mut backend, Arc::clone(&hub));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    let placeholder = grid_text(&backend);
    assert!(
        placeholder.contains("GPU #7"),
        "placeholder should identify surface id: {placeholder}"
    );

    // Build a GpuScene2D with circle, rect, and quadratic edge, rasterize on CPU, and publish.
    let mut scene = GpuScene2D::new(Camera2D::new([96.0, 64.0]));
    scene.push_edge(EdgeInstance::quad_bezier(
        PrimitiveId(1),
        [-30.0, 0.0],
        [0.0, -25.0],
        [30.0, 0.0],
        3.0,
        ColorRgba32::from_hex(0x38BDF8, 1.0),
        1.0,
    ));
    scene.push_rounded_rect(RoundedRectInstance::new(
        PrimitiveId(2),
        [-24.0, -10.0],
        [48.0, 20.0],
        4.0,
        ColorRgba32::from_hex(0x22C55E, 1.0),
        ColorRgba32::WHITE,
        1.5,
    ));
    scene.push_circle(CircleInstance::new(
        PrimitiveId(3),
        [0.0, 0.0],
        12.0,
        ColorRgba32::from_hex(0xF97316, 1.0),
        ColorRgba32::WHITE,
        2.0,
    ));
    assert!(publish_scene_cpu(&hub, 7, &scene, 96, 64, 1));

    backend.paint_with_store(&store);
    let rendered = grid_text(&backend);
    assert!(
        !rendered.contains("Waiting for frame"),
        "live frame should replace placeholder: {rendered}"
    );
    assert!(rendered.contains('▀'), "expected rasterized scene pixels: {rendered}");

    // Kitty protocol emits graphics escape for live surface.
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    backend.paint_with_store(&store);
    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    assert!(String::from_utf8_lossy(&ansi).contains("\x1b_G"));
}

#[test]
fn dynamic_measure_hook_tracks_live_metrics_and_handles_direct_rgba_lease() {
    let hub = Arc::new(GpuSurfaceFrameHub::new());
    let rgba = [64u8, 180, 255, 255].repeat(8 * 8);
    let lease = cpu_rgba_lease(1, 8, 8, 1, rgba).expect("lease");
    assert!(hub.publish_surface(1, lease));

    let (store, changes, node) = build_gpu_scene(16, 6, 1);
    let mut backend = TuiBackend::new(16, 6);
    crate::register_on_with_hub(&mut backend, hub);
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    let hook = GpuCanvasTuiMeasureHook::new(CellMetrics::new(8.0, 16.0));
    let measurer = CellTextMeasurer::new(CellMetrics::new(11.0, 22.0), true);
    let resolved = ResolvedTextStyle::default();
    let ctx = LeafMeasureContext {
        store: &store,
        node,
        known_dimensions: Size { width: None, height: None },
        available_space: Size {
            width: AvailableSpace::MaxContent,
            height: AvailableSpace::MaxContent,
        },
        text_measurer: &measurer,
        resolved_text: &resolved,
        aspect_ratio: None,
    };
    let size = hook.measure(&ctx).expect("gpu canvas measure");
    assert_eq!(size.width, 32.0 * 11.0);
    assert_eq!(size.height, 12.0 * 22.0);
}

#[cfg(feature = "wgpu")]
#[test]
fn wgpu_offscreen_or_cpu_fallback_produces_valid_rgba8() {
    let mut scene = GpuScene2D::new(Camera2D::new([64.0, 48.0]));
    scene.set_clear_color(ColorRgba32::new(0.5, 0.5, 0.5, 1.0));
    scene.push_circle(CircleInstance::new(
        PrimitiveId(1),
        [0.0, 0.0],
        16.0,
        ColorRgba32::from_hex(0x38BDF8, 1.0),
        ColorRgba32::WHITE,
        2.0,
    ));
    let mut gpu = crate::wgpu_readback::OffscreenWgpuCanvas::try_new();
    let mut rgba = Vec::new();
    assert!(crate::wgpu_readback::render_scene_with_fallback(
        gpu.as_mut(),
        &mut scene,
        64,
        48,
        &mut rgba,
    ));
    assert_eq!(rgba.len(), 64 * 48 * 4);

    if let Some(ref mut canvas) = gpu {
        // Rgba8Unorm check: clear color 0.5 must read back ~128 (NOT sRGB-encoded ~188).
        assert!(
            (i16::from(rgba[0]) - 128).abs() <= 4,
            "expected Rgba8Unorm ~128 without double-gamma, got {}",
            rgba[0]
        );

        // Oversized dimension must fail gracefully (no panic) and trigger CPU fallback.
        let mut oversized = Vec::new();
        assert!(!canvas.render_rgba(&mut scene, u32::MAX, 16, &mut oversized));

        // Distinct GpuScene2D with identical geometry_generation must invalidate cached VBs.
        let mut scene_a = GpuScene2D::new(Camera2D::new([32.0, 32.0]));
        scene_a.set_clear_color(ColorRgba32::new(0.0, 0.0, 0.0, 1.0));
        scene_a.push_circle(CircleInstance::new(
            PrimitiveId(1),
            [0.0, 0.0],
            12.0,
            ColorRgba32::new(1.0, 0.0, 0.0, 1.0),
            ColorRgba32::TRANSPARENT,
            0.0,
        ));
        let mut scene_b = GpuScene2D::new(Camera2D::new([32.0, 32.0]));
        scene_b.set_clear_color(ColorRgba32::new(0.0, 0.0, 0.0, 1.0));
        scene_b.push_circle(CircleInstance::new(
            PrimitiveId(1),
            [0.0, 0.0],
            12.0,
            ColorRgba32::new(0.0, 0.0, 1.0, 1.0),
            ColorRgba32::TRANSPARENT,
            0.0,
        ));
        assert_eq!(scene_a.geometry_generation(), scene_b.geometry_generation());
        let mut out_a = Vec::new();
        let mut out_b = Vec::new();
        assert!(canvas.render_rgba(&mut scene_a, 32, 32, &mut out_a));
        assert!(canvas.render_rgba(&mut scene_b, 32, 32, &mut out_b));
        let center = (16 * 32 + 16) * 4;
        assert!(out_a[center] > 200 && out_a[center + 2] < 30, "scene_a should be red");
        assert!(out_b[center + 2] > 200 && out_b[center] < 30, "scene_b should be blue (not stale scene_a)");
    }
}

#[test]
fn shared_hub_default_stride_validation_lod_culling_labels_and_bordered_placeholder() {
    use nativeview_backend_tui::CellRect;
    use nativeview_gpu_canvas::labels::LabelInstance;
    use nativeview_resources::external_frame::FramePixelFormat;
    use nativeview_tables::tables::Visual;

    // Default register_on binds GpuSurfaceFrameHub::shared().
    let sys = crate::GpuCanvasTuiSystem::new();
    assert!(Arc::ptr_eq(sys.hub(), &GpuSurfaceFrameHub::shared()));

    // Extreme aspect ratio on 1-row stage never overflows stage bounds (P1 #7).
    let stage = CellRect::new(2, 3, 20, 1);
    let fitted = crate::fit_cell_rect(stage, 0.5, 4000, 1);
    assert!(fitted.x >= stage.x && fitted.right() <= stage.right());
    assert!(fitted.y >= stage.y && fitted.bottom() <= stage.bottom());

    // Corrupt stride (0 < stride < row_bytes) must be rejected (P1 #10).
    let mut scratch = Vec::new();
    assert!(!crate::unpack_rgba8(&[255u8; 64], 4, 4, 2, FramePixelFormat::Rgba8, &mut scratch));

    // Bordered placeholder stays within content_rect (top-left border glyph preserved).
    let (mut store, mut changes, node) = build_gpu_scene(16, 6, 99);
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(node)
            .border_width(1.0)
            .border_color(nativeview_store::Rgba::rgb(120, 130, 140));
        tx.commit_into(&mut changes);
    }
    let mut backend = TuiBackend::new(16, 6);
    crate::register_on_with_hub(&mut backend, Arc::new(GpuSurfaceFrameHub::new()));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    assert_eq!(backend.grid().glyph_str(0, 0), "┌");

    // CPU LOD culling matches CIRCLES_WGSL and EDGES_WGSL, and labels render into output.
    let mut scene = GpuScene2D::new(Camera2D::new([64.0, 32.0]));
    scene.set_clear_color(ColorRgba32::new(0.0, 0.0, 0.0, 1.0));
    let mut culled_edge = EdgeInstance::line(
        PrimitiveId(1),
        [-20.0, 0.0],
        [20.0, 0.0],
        0.4,
        ColorRgba32::WHITE,
    );
    culled_edge.lod_min_px = 0.6;
    scene.push_edge(culled_edge);
    let mut culled_circle = CircleInstance::new(
        PrimitiveId(2),
        [0.0, 0.0],
        1.0,
        ColorRgba32::WHITE,
        ColorRgba32::TRANSPARENT,
        0.0,
    );
    culled_circle.lod_min_px = 5.0;
    scene.push_circle(culled_circle);
    let mut culled_rgba = Vec::new();
    assert!(crate::rasterize_scene_cpu(&scene, 64, 32, &mut culled_rgba));
    assert!(
        culled_rgba.as_chunks::<4>().0.iter().all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0),
        "LOD-culled edge and circle must not paint pixels"
    );

    // Adding a label renders visible bright pixels on CPU.
    scene.push_label(LabelInstance::new(
        PrimitiveId(3),
        [0.0, 0.0],
        "HI",
        14.0,
        ColorRgba32::WHITE,
    ));
    let mut lbl_rgba = Vec::new();
    assert!(crate::rasterize_scene_cpu(&scene, 64, 32, &mut lbl_rgba));
    assert!(
        lbl_rgba.as_chunks::<4>().0.iter().any(|p| p[0] > 100),
        "rasterize_scene_cpu should rasterize scene labels"
    );
}
