//! Pixel-verified Skia tests for Wave 3.42: `Overflow::Clip`, `CornerCurve::Continuous`
//! squircles (fill, border, clip), `BoxShape` (`clip-path`), and `Scroll::fading_edge_length`
//! with warm zero-alloc verification (`CountingAlloc == 0`).

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{CpuSkiaSurface, PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    CornerCurve, Layout, Overflow, Scroll, ScrollAxes, Scrollbars, Visual, register_core_tables,
};
use nativeview_tables::{BoxShape, BoxShapeRes, pct};
use nativeview_test_support::count_allocs;

fn make_backend(vw: f32, vh: f32) -> SkiaBackend<nativeview_layout::TaffyStoreLayout> {
    let mut backend = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: vw,
            height: vh,
            scale_factor: 1.0,
        },
    );
    backend
}

fn pixel(pb: &PixelBuffer, x: u32, y: u32) -> (u8, u8, u8) {
    pb.get_rgb(x, y).unwrap_or((0, 0, 0))
}

#[test]
fn continuous_squircle_differs_from_circular_arc_in_pixels() {
    register_core_tables();
    let render_box = |curve: CornerCurve| -> PixelBuffer {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
        let card = tx.create();
        tx.edit::<Layout>(card)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(card)
            .background(Rgba::WHITE)
            .border_radius(24.0)
            .corner_curve(curve);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);

        let mut backend = make_backend(120.0, 120.0);
        backend.commit(&store, &changes).unwrap();
        let mut pb = PixelBuffer::new(120, 120);
        backend.rasterize(&mut pb, ColorRgba::BLACK);
        pb
    };

    let circ = render_box(CornerCurve::Circular);
    let cont = render_box(CornerCurve::Continuous);

    // Center is solid white in both; sharp corner (0, 0) is black in both.
    assert_eq!(pixel(&circ, 50, 50), (255, 255, 255));
    assert_eq!(pixel(&cont, 50, 50), (255, 255, 255));
    assert_eq!(pixel(&circ, 0, 0), (0, 0, 0));
    assert_eq!(pixel(&cont, 0, 0), (0, 0, 0));

    // Continuous clothoid curves gently earlier than circular arc: count differing corner pixels.
    let mut diff_pixels = 0usize;
    for y in 0..40 {
        for x in 0..40 {
            if pixel(&circ, x, y).0.abs_diff(pixel(&cont, x, y).0) > 8 {
                diff_pixels += 1;
            }
        }
    }
    assert!(
        diff_pixels >= 10,
        "expected visible pixel difference between Circular and Continuous squircle corners, got {diff_pixels}"
    );
}

#[test]
fn overflow_clip_and_clip_path_clip_pixels_accurately() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(160.0))
        .height(Length::points(100.0));
    tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

    // 1. 40x40 `overflow: clip` box with an 80x40 green child.
    let clip_box = tx.create();
    tx.edit::<Layout>(clip_box)
        .width(Length::points(40.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(clip_box)
        .overflow_x(Overflow::Clip)
        .overflow_y(Overflow::Clip);
    let wide = tx.create();
    tx.edit::<Layout>(wide)
        .width(Length::points(80.0))
        .height(Length::points(40.0))
        .flex_shrink(0.0);
    tx.edit::<Visual>(wide).background(Rgba::rgb(0, 255, 0));
    tx.set_children(clip_box, &[wide]);

    // 2. 60x60 red box with `clip-path: circle(50% at 50% 50%)`.
    let circle_box = tx.create();
    tx.edit::<Layout>(circle_box)
        .width(Length::points(60.0))
        .height(Length::points(60.0));
    tx.edit::<Visual>(circle_box)
        .background(Rgba::rgb(255, 0, 0))
        .clip_path(Some(&BoxShapeRes(BoxShape::circle(pct(50.0), pct(50.0), pct(50.0)))));

    tx.set_children(NodeId::ROOT, &[clip_box, circle_box]);
    tx.commit_into(&mut changes);

    let mut backend = make_backend(160.0, 100.0);
    backend.commit(&store, &changes).unwrap();
    let mut pb = PixelBuffer::new(160, 100);
    backend.rasterize(&mut pb, ColorRgba::BLACK);

    // `overflow: clip` paints inside x=20 and clips outside x=60.
    assert_eq!(pixel(&pb, 20, 20), (0, 255, 0));
    assert_eq!(pixel(&pb, 60, 20), (0, 0, 0));

    // `clip-path: circle(50%)` paints red at center (30, 70) and clips corner (2, 42).
    assert_eq!(pixel(&pb, 30, 70), (255, 0, 0));
    assert_eq!(pixel(&pb, 2, 42), (0, 0, 0));
}

#[test]
fn scroll_fading_edge_fades_active_edges_with_zero_warm_allocs() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroller = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(sc).background(Rgba::BLACK);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .scrollbars(Scrollbars::Never)
            .fading_edge_length(30.0);

        let content = tx.create();
        tx.edit::<Layout>(content)
            .width(Length::points(100.0))
            .height(Length::points(300.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(content).background(Rgba::WHITE);
        tx.set_children(sc, &[content]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };

    let mut backend = make_backend(100.0, 100.0);
    backend.commit(&store, &changes).unwrap();
    let mut pb = PixelBuffer::new(100, 100);
    backend.rasterize(&mut pb, ColorRgba::BLACK);

    // At scroll=0: top edge (y=2) stays full white, middle (y=50) is white, bottom edge (y=98) fades toward black.
    assert!(pixel(&pb, 50, 2).0 > 240, "top edge should not fade at scroll=0, got {:?}", pixel(&pb, 50, 2));
    assert!(pixel(&pb, 50, 50).0 > 240);
    assert!(pixel(&pb, 50, 98).0 < 40, "bottom edge should fade at scroll=0, got {:?}", pixel(&pb, 50, 98));
    assert!(pixel(&pb, 50, 85).0 > 60 && pixel(&pb, 50, 85).0 < 200, "mid-fade pixel should be intermediate");

    // Scroll to middle (y=100): BOTH top and bottom edges fade!
    backend.set_scroll_offset(&store, scroller, 0.0, 100.0);
    backend.rasterize(&mut pb, ColorRgba::BLACK);
    assert!(pixel(&pb, 50, 2).0 < 40, "top edge must fade when scrolled, got {:?}", pixel(&pb, 50, 2));
    assert!(pixel(&pb, 50, 50).0 > 240);
    assert!(pixel(&pb, 50, 98).0 < 40, "bottom edge must fade in middle, got {:?}", pixel(&pb, 50, 98));

    // Warm steady-state replay on a persistent `CpuSkiaSurface` with active fading edges must allocate 0 Rust heap bytes.
    let mut surface = CpuSkiaSurface::new(100, 100).expect("cpu skia surface");
    {
        let (scene, registry) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
            .unwrap();
    }
    let (res, allocs) = count_allocs(|| {
        let (scene, registry) = backend.scene_paint_parts();
        surface.render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
    });
    res.unwrap();
    assert_eq!(allocs, 0, "warm Skia replay with fading edges must be zero-alloc");
}

#[test]
fn scroll_fading_edge_never_dims_overlay_scrollbar_thumb() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroller = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(sc).background(Rgba::BLACK);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .scrollbars(Scrollbars::Auto)
            .fading_edge_length(35.0);

        let content = tx.create();
        tx.edit::<Layout>(content)
            .width(Length::points(200.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(content).background(Rgba::WHITE);
        tx.set_children(sc, &[content]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };

    let mut backend = make_backend(200.0, 100.0);
    backend.commit(&store, &changes).unwrap();
    // Scroll slightly past top (y = 20) so BOTH top fading edge and bottom fading edge are active,
    // while the vertical overlay scrollbar thumb starts inside the top fade band (y ≈ 7..30).
    backend.set_scroll_offset(&store, scroller, 0.0, 20.0);
    let mut pb_faded = PixelBuffer::new(200, 100);
    backend.rasterize(&mut pb_faded, ColorRgba::BLACK);

    // Content at x=50 inside the top fade band (y=8) is dimmed by the fading-edge mask.
    assert!(
        pixel(&pb_faded, 50, 8).0 < 120,
        "content inside top fade band should be dimmed, got {:?}",
        pixel(&pb_faded, 50, 8)
    );

    // Compare against BOTH an identical `Scrollbars::Never` faded reference AND an identical
    // unfaded reference (`fading_edge_length = 0.0`): the thumb over the top fade band must be
    // distinctly brighter than the faded content underneath and retain full un-dimmed thumb color.
    let thumb_px = pixel(&pb_faded, 194, 12);
    let mut changes_never = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).scrollbars(Scrollbars::Never);
        tx.commit_into(&mut changes_never);
    }
    backend.commit(&store, &changes_never).unwrap();
    let mut pb_hidden = PixelBuffer::new(200, 100);
    backend.rasterize(&mut pb_hidden, ColorRgba::BLACK);
    let hidden_px = pixel(&pb_hidden, 194, 12);
    assert_ne!(
        thumb_px, hidden_px,
        "overlay thumb must paint visibly above the faded content band"
    );
    // Notice `SCROLLBAR_THUMB_COLOR = rgba(148, 163, 184, 150)` has higher B than R, whereas gray
    // faded white content has R == G == B: check exact blue-over-red chroma delta matches unfaded!
    let mut changes_unfade = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller)
            .scrollbars(Scrollbars::Auto)
            .fading_edge_length(0.0);
        tx.commit_into(&mut changes_unfade);
    }
    backend.commit(&store, &changes_unfade).unwrap();
    let mut pb_unfade = PixelBuffer::new(200, 100);
    backend.rasterize(&mut pb_unfade, ColorRgba::BLACK);
    let unfade_thumb_px = pixel(&pb_unfade, 194, 12);
    let faded_chroma = i16::from(thumb_px.2) - i16::from(thumb_px.0);
    let unfaded_chroma = i16::from(unfade_thumb_px.2) - i16::from(unfade_thumb_px.0);
    assert!(
        faded_chroma >= 18 && (faded_chroma - unfaded_chroma).abs() <= 4,
        "thumb chroma over top fade band ({faded_chroma}, px={thumb_px:?}) must match un-dimmed thumb ({unfaded_chroma}, px={unfade_thumb_px:?})"
    );
}

#[test]
fn rtl_scrollbar_thumb_renders_on_left_edge_and_matches_oracle() {
    use nativeview_tables::tables::{Direction, FlexDirection};

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroller = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column)
            .direction(Direction::Rtl);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .scrollbars(Scrollbars::Auto);
        let content = tx.create();
        tx.edit::<Layout>(content)
            .width(Length::points(200.0))
            .height(Length::points(400.0))
            .flex_shrink(0.0);
        tx.edit::<Visual>(content).background(Rgba::WHITE);
        tx.set_children(sc, &[content]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };

    let mut backend = make_backend(200.0, 100.0);
    backend.commit(&store, &changes).unwrap();
    let mut pb = PixelBuffer::new(200, 100);
    backend.rasterize(&mut pb, ColorRgba::BLACK);

    // Under RTL, vertical overlay thumb sits on the LEFT edge (x ≈ 5), NOT the right edge (x ≈ 194),
    // and the display-list oracle agrees with the emitted FillRoundedRect thumb position.
    let left_px = pixel(&pb, 5, 12);
    let right_px = pixel(&pb, 194, 12);
    assert_ne!(left_px, (255, 255, 255), "RTL vertical thumb must paint on left edge, got {left_px:?}");
    assert_eq!(right_px, (255, 255, 255), "RTL right edge must remain plain content, got {right_px:?}");
    let dl = backend.materialize_display_list();
    let has_left_thumb = dl.ops.iter().any(|op| {
        matches!(
            op,
            nativeview_backend_skia::PaintOp::FillRoundedRect { rect, .. }
                if rect.x < 10.0 && rect.width <= 8.0 && rect.height >= 16.0
        )
    });
    assert!(has_left_thumb, "RTL display list must emit left-edge overlay scrollbar thumb");
    let _ = scroller;
}
