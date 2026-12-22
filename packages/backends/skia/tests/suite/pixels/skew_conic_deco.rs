//! Skia pixel tests for Style IR v2 Slice S8:
//! `BackgroundFill::Conic` (12 o'clock start, clockwise sweep), `Transform::{skew_x, skew_y}`,
//! and `TextDecorationStyle` (Solid, Double, Dotted, Dashed, Wavy).

use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, Layout, Position, TextContent, TextDecoration,
    TextDecorationStyle, Transform, Typography, Visual,
};

fn make_backend(vw: f32, vh: f32, with_fonts: bool) -> SkiaBackend<nativeview_layout::TaffyStoreLayout> {
    let text = if with_fonts {
        CosmicTextEngine::shared()
    } else {
        Arc::new(CosmicTextEngine::new_without_system_fonts())
    };
    let mut backend = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        text,
    );
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: vw, height: vh, scale_factor: 1.0 },
    );
    backend
}

#[test]
fn conic_gradient_starts_at_12_oclock_and_sweeps_clockwise() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(120.0));
        // Sharp quadrant conic: [0..0.25) red (top-right), [0.25..0.5) green (bottom-right),
        // [0.5..0.75) blue (bottom-left), [0.75..1.0] yellow (top-left).
        let conic = BackgroundFillRes(BackgroundFill::conic_deg(
            0.5,
            0.5,
            0.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(0.249, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(0.251, ColorRgba::rgb(0, 255, 0)),
                GradientStop::new(0.499, ColorRgba::rgb(0, 255, 0)),
                GradientStop::new(0.501, ColorRgba::rgb(0, 0, 255)),
                GradientStop::new(0.749, ColorRgba::rgb(0, 0, 255)),
                GradientStop::new(0.751, ColorRgba::rgb(255, 255, 0)),
                GradientStop::new(1.0, ColorRgba::rgb(255, 255, 0)),
            ],
        ));
        tx.edit::<Visual>(NodeId::ROOT).background_fill(Some(&conic));
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(120.0, 120.0, false);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(120, 120);
    backend.rasterize(&mut buf, ColorRgba::BLACK);

    let tr = buf.get_rgb(90, 30).unwrap();
    let br = buf.get_rgb(90, 90).unwrap();
    let bl = buf.get_rgb(30, 90).unwrap();
    let tl = buf.get_rgb(30, 30).unwrap();
    assert!(tr.0 > 240 && tr.1 < 15 && tr.2 < 15, "top-right must be red, got {tr:?}");
    assert!(br.0 < 15 && br.1 > 240 && br.2 < 15, "bottom-right must be green, got {br:?}");
    assert!(bl.0 < 15 && bl.1 < 15 && bl.2 > 240, "bottom-left must be blue, got {bl:?}");
    assert!(tl.0 > 240 && tl.1 > 240 && tl.2 < 15, "top-left must be yellow, got {tl:?}");
}

#[test]
fn conic_gradient_hard_stops_and_non_square_45deg_angle() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(100.0));
        // Hard stops (duplicate offsets) starting at 45° CW from 12 o'clock on a 200x100 box:
        // [0..0.5) red (45°..225° -> bottom-right half across the 45° diagonal)
        // [0.5..1.0] blue (225°..45° -> top-left half across the 45° diagonal)
        let conic = BackgroundFillRes(BackgroundFill::conic_deg(
            0.5,
            0.5,
            45.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(0.5, ColorRgba::rgb(255, 0, 0)),
                GradientStop::new(0.5, ColorRgba::rgb(0, 0, 255)),
                GradientStop::new(1.0, ColorRgba::rgb(0, 0, 255)),
            ],
        ));
        tx.edit::<Visual>(NodeId::ROOT).background_fill(Some(&conic));
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(200.0, 100.0, false);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(200, 100);
    backend.rasterize(&mut buf, ColorRgba::BLACK);

    // Center is (100, 50). True 45° ray passes through (100 + d, 50 - d).
    // If elliptically distorted by 2:1 box aspect, (140, 20) (dx=40, dy=-30, true angle ~53°)
    // would appear at ~37° (wrong half!). With true isotropic angles, (140, 20) is >45° -> red,
    // while (120, 10) (dx=20, dy=-40, true angle ~26.6°) is <45° -> blue.
    let past_45 = buf.get_rgb(140, 20).unwrap();
    let before_45 = buf.get_rgb(120, 10).unwrap();
    assert!(past_45.0 > 240 && past_45.2 < 15, "dx=40,dy=-30 (53°) must be red, got {past_45:?}");
    assert!(before_45.2 > 240 && before_45.0 < 15, "dx=20,dy=-40 (26.6°) must be blue, got {before_45:?}");
}

#[test]
fn skewed_box_paints_sheared_parallelogram() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(240.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        let box_id = tx.create();
        tx.edit::<Layout>(box_id)
            .position(Position::Absolute)
            .inset_left(Length::points(20.0))
            .inset_top(Length::points(20.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(box_id).background(Rgba::rgb(0, 200, 255));
        tx.edit::<Transform>(box_id)
            .origin_x(0.0)
            .origin_y(0.0)
            .skew_x(45.0);
        tx.set_children(NodeId::ROOT, &[box_id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(240.0, 120.0, false);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(240, 120);
    backend.rasterize(&mut buf, ColorRgba::BLACK);

    // At y = 80 (ly = 60), skewX(45) shifts the box right by +60 -> spans x in [80..160].
    assert_eq!(buf.get_rgb(140, 80), Some((0, 200, 255)), "sheared overhang must be painted");
    assert_eq!(buf.get_rgb(30, 80), Some((0, 0, 0)), "empty shear wedge must stay black");
}

#[test]
fn text_decoration_styles_paint_distinct_underlines() {
    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    register_core_tables();
    let render = |style: TextDecorationStyle| -> Vec<u32> {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(200.0))
                .height(Length::points(60.0));
            tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
            let t = tx.create();
            tx.edit::<Layout>(t)
                .width(Length::points(180.0))
                .height(Length::points(40.0));
            tx.edit::<Typography>(t)
                .color(Rgba::WHITE)
                .font_size(24.0)
                .text_decoration(TextDecoration::UNDERLINE)
                .text_decoration_style(style);
            tx.edit::<TextContent>(t).text("MMMMMM");
            tx.set_children(NodeId::ROOT, &[t]);
            tx.commit_into(&mut changes);
        }
        let mut backend = make_backend(200.0, 60.0, true);
        backend.commit(&store, &changes).expect("commit");
        let mut buf = PixelBuffer::new(200, 60);
        backend.rasterize(&mut buf, ColorRgba::BLACK);
        buf.pixels().to_vec()
    };

    let solid = render(TextDecorationStyle::Solid);
    let double = render(TextDecorationStyle::Double);
    let dotted = render(TextDecorationStyle::Dotted);
    let dashed = render(TextDecorationStyle::Dashed);
    let wavy = render(TextDecorationStyle::Wavy);
    assert_ne!(solid, double, "Double must differ from Solid");
    assert_ne!(solid, dotted, "Dotted must differ from Solid");
    assert_ne!(solid, dashed, "Dashed must differ from Solid");
    assert_ne!(solid, wavy, "Wavy must differ from Solid");
    assert_ne!(dotted, dashed, "Dotted must differ from Dashed");

    // Verify `Wavy` actually oscillates vertically across x-columns in the underline band
    // (not a flat straight bar): compute per-column vertical luminance centroid below baseline.
    let underline_band = |px: &[u32]| -> (f32, f32) {
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for x in 10..90usize {
            let mut sum_w = 0.0f32;
            let mut sum_wy = 0.0f32;
            for y in 26..42usize {
                let p = px[y * 200 + x];
                let r = (p & 0xFF) as f32;
                if r > 20.0 {
                    sum_w += r;
                    sum_wy += r * y as f32;
                }
            }
            if sum_w > 0.0 {
                let cy = sum_wy / sum_w;
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
            }
        }
        (min_y, max_y)
    };
    let (s_min, s_max) = underline_band(&solid);
    let (w_min, w_max) = underline_band(&wavy);
    assert!(
        (w_max - w_min) > (s_max - s_min) + 1.5,
        "Wavy underline must oscillate vertically by >1.5px vs Solid: wavy=({w_min:.2}..{w_max:.2}), solid=({s_min:.2}..{s_max:.2})"
    );
}

#[test]
fn text_decoration_warm_paint_is_zero_alloc_and_clips_overflowing_lines() {
    use nativeview_backend_skia::CpuSkiaSurface;
    use nativeview_test_support::count_allocs;

    let engine = CosmicTextEngine::shared();
    if !engine.has_system_fonts() {
        return;
    }
    register_core_tables();

    let (_, probe_allocs) = count_allocs(|| std::hint::black_box(vec![1u8; 32]).len());
    assert!(probe_allocs >= 1, "CountingAlloc positive probe must detect allocations");

    // 1. Warm repaint of Wavy / Dotted / Dashed / Double decorations allocates 0 bytes on Rust heap.
    for style in [
        TextDecorationStyle::Wavy,
        TextDecorationStyle::Dotted,
        TextDecorationStyle::Dashed,
        TextDecorationStyle::Double,
    ] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(200.0))
                .height(Length::points(60.0));
            tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
            let t = tx.create();
            tx.edit::<Layout>(t)
                .width(Length::points(180.0))
                .height(Length::points(40.0));
            tx.edit::<Typography>(t)
                .color(Rgba::rgb(255, 64, 64))
                .font_size(20.0)
                .text_decoration(TextDecoration::UNDERLINE)
                .text_decoration_style(style);
            tx.edit::<TextContent>(t).text("Decorated");
            tx.set_children(NodeId::ROOT, &[t]);
            tx.commit_into(&mut changes);
        }
        let mut backend = make_backend(200.0, 60.0, true);
        backend.commit(&store, &changes).expect("commit");
        let mut surface = CpuSkiaSurface::new(200, 60).expect("cpu skia surface");
        let (scene, registry) = backend.scene_paint_parts();
        // Warm paragraph blob + cached decoration Path / PathEffect on frame 1.
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
            .expect("warm render");
        // Frame 2 must reuse cached wavy Path / PathEffect with 0 Rust heap allocations.
        let ((), allocs) = count_allocs(|| {
            surface
                .render_scene_cached_with_plugins(
                    scene,
                    1.0,
                    ColorRgba::BLACK,
                    Some((&store, registry)),
                )
                .expect("cached render");
        });
        assert_eq!(allocs, 0, "warm repaint for {style:?} decoration must allocate 0 bytes");
    }

    // 2. Height-clamped multiline paragraph must NOT bleed clipped line decorations below its box.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);
        let t = tx.create();
        tx.edit::<Layout>(t)
            .width(Length::points(80.0))
            .height(Length::points(18.0));
        tx.edit::<Typography>(t)
            .color(Rgba::rgb(255, 0, 0))
            .font_size(14.0)
            .text_decoration(TextDecoration::UNDERLINE)
            .text_decoration_style(TextDecorationStyle::Wavy);
        tx.edit::<TextContent>(t).text("Line one wraps to line two and line three");
        tx.set_children(NodeId::ROOT, &[t]);
        tx.commit_into(&mut changes);
    }
    let mut backend = make_backend(120.0, 80.0, true);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(120, 80);
    backend.rasterize(&mut buf, ColorRgba::BLACK);
    for y in 26..75u32 {
        for x in 0..100u32 {
            assert_eq!(
                buf.get_rgb(x, y),
                Some((0, 0, 0)),
                "clipped multiline decoration leaked at ({x}, {y})"
            );
        }
    }
}
