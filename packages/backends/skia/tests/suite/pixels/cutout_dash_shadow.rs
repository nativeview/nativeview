//! Skia CPU raster pixel & zero-alloc tests for Wave 2A:
//! - Transparent `MaskImage::cutout` punching through an avatar + outer ring over a gradient with
//!   zero `saveLayer` and zero warm allocations (`CountingAlloc == 0`)
//! - Evenly-distributed rounded-cap dashed circle (`DashPattern::rounded_even`) with zero seam drift
//! - Reversed CSS box-shadow z-order (index 0 paints above index 1) and `BorderStyle::None` zero
//!   inset-shadow border inset

use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{
    CpuSkiaSurface, DisplayList, GpuSurfaceBackend, PaintOp, PixelBuffer, SkiaBackend,
};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::shape::{BoxShape, DimCoord};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, BorderStyle, BoxBorders, BoxShadow, BoxShadows,
    CornerCurve, DashPattern, Layout, MaskImage, MaskImageRes, Position, ResolvedBoxBorders,
    ResolvedSideBorder, Transform, Visual,
};
use nativeview_test_support::count_allocs;

static SERIAL: Mutex<()> = Mutex::new(());

fn make_backend(vw: f32, vh: f32) -> SkiaBackend<nativeview_layout::TaffyStoreLayout> {
    let mut backend = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: vw, height: vh, scale_factor: 1.0 },
    );
    backend
}

fn expected_bg_gradient(x: u32) -> (u8, u8, u8) {
    let t = (x as f32 + 0.5) / 160.0;
    (
        (200.0 * t).round().clamp(0.0, 255.0) as u8,
        60,
        (200.0 * (1.0 - t)).round().clamp(0.0, 255.0) as u8,
    )
}

fn assert_rgb_close(actual: (u8, u8, u8), expected: (u8, u8, u8), tol: i32, label: &str) {
    assert!(
        (i32::from(actual.0) - i32::from(expected.0)).abs() <= tol
            && (i32::from(actual.1) - i32::from(expected.1)).abs() <= tol
            && (i32::from(actual.2) - i32::from(expected.2)).abs() <= tol,
        "{label}: expected ~{expected:?} (±{tol}), got {actual:?}"
    );
}

#[test]
fn cutout_punches_avatar_and_outer_ring_over_gradient_with_zero_allocs() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    register_core_tables();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let grad = BackgroundFillRes(BackgroundFill::linear(
        90.0,
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(0, 60, 200)),
            GradientStop::new(1.0, ColorRgba::rgb(200, 60, 0)),
        ],
    ));
    let unclipped_cut = MaskImageRes(MaskImage::cutout_one(BoxShape::circle(
        DimCoord::frac(0.85),
        DimCoord::frac(0.85),
        DimCoord::frac(0.35),
    )));
    let avatar = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(160.0))
            .height(Length::points(160.0));
        tx.edit::<Visual>(NodeId::ROOT).background_fill(Some(&grad));

        let mut ring_borders = BoxBorders::EMPTY;
        ring_borders.set_ring_width(6.0);
        ring_borders.set_ring_offset_width(2.0);
        ring_borders.set_ring_color(Rgba::rgb(0, 255, 80));

        let av = tx.create();
        tx.edit::<Layout>(av)
            .position(Position::Absolute)
            .inset_left(Length::points(40.0))
            .inset_top(Length::points(40.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(av)
            .background(Rgba::rgb(240, 240, 240))
            .border_radius(40.0)
            .box_borders(Some(&ring_borders))
            .mask_image(Some(&unclipped_cut));
        tx.edit::<Transform>(av).translate_x(0.0);
        tx.set_children(NodeId::ROOT, &[av]);
        tx.commit_into(&mut changes);
        av
    };

    let mut backend = make_backend(160.0, 160.0);
    backend.commit(&store, &changes).expect("commit");
    let mut surface = CpuSkiaSurface::new(160, 160).expect("cpu skia surface");
    let mut buf = PixelBuffer::new(160, 160);
    let render = |surface: &mut CpuSkiaSurface,
                  backend: &mut SkiaBackend<_>,
                  store: &NodeStore,
                  buf: &mut PixelBuffer| {
        let (scene, registry) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, registry)))
            .expect("render scene");
        surface.copy_to_pixel_buffer(buf).expect("readback");
    };
    render(&mut surface, &mut backend, &store, &mut buf);

    // Avatar center (80, 80) stays intact white.
    assert_rgb_close(buf.get_rgb(80, 80).unwrap(), (240, 240, 240), 2, "avatar center");
    // Left outer ring (35, 80) is strictly outside the 80x80 box ([40..120]) and stays visible green (`!clip_to_box`).
    assert_rgb_close(buf.get_rgb(35, 80).unwrap(), (0, 255, 80), 4, "left outer ring");
    // Cutout punches straight through BOTH avatar interior (98, 98) and outer ring (112, 112),
    // revealing exact background gradient colors.
    assert_rgb_close(
        buf.get_rgb(98, 98).unwrap(),
        expected_bg_gradient(98),
        6,
        "cutout through avatar interior",
    );
    assert_rgb_close(
        buf.get_rgb(112, 112).unwrap(),
        expected_bg_gradient(112),
        6,
        "cutout through outer ring",
    );

    // Warm zero-alloc guard for zero-saveLayer cutout replay.
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(avatar).translate_x(1.0);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("warmup commit");
    }
    render(&mut surface, &mut backend, &store, &mut buf);
    let ((), allocs) = count_allocs(|| {
        for step in 1..=4u32 {
            let mut tx = store.tx();
            tx.edit::<Transform>(avatar).translate_x(step as f32);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("warm commit");
            render(&mut surface, &mut backend, &store, &mut buf);
        }
    });
    assert_eq!(
        allocs, 0,
        "warm composite + Skia zero-saveLayer cutout replay must perform 0 Rust allocs, got {allocs}"
    );

    // Switching to `cutout_clipped` (`clip_to_box: true`) clips the outer ring at (35, 80)
    // while still punching the cutout hole at (98, 98) with zero `saveLayer` and zero warm allocs.
    let clipped_cut = MaskImageRes(MaskImage::cutout_clipped([BoxShape::circle(
        DimCoord::frac(0.85),
        DimCoord::frac(0.85),
        DimCoord::frac(0.35),
    )]));
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(avatar).translate_x(0.0);
        tx.edit::<Visual>(avatar).mask_image(Some(&clipped_cut));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("clipped commit");
    render(&mut surface, &mut backend, &store, &mut buf);
    assert_rgb_close(
        buf.get_rgb(35, 80).unwrap(),
        expected_bg_gradient(35),
        6,
        "clipped cutout removes outer ring outside box",
    );
    assert_rgb_close(
        buf.get_rgb(98, 98).unwrap(),
        expected_bg_gradient(98),
        6,
        "clipped cutout still punches avatar interior",
    );
    let ((), clipped_allocs) = count_allocs(|| {
        for step in 1..=4u32 {
            let mut tx = store.tx();
            tx.edit::<Transform>(avatar).translate_x(step as f32);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("warm clipped commit");
            render(&mut surface, &mut backend, &store, &mut buf);
        }
    });
    assert_eq!(
        clipped_allocs, 0,
        "warm composite + Skia zero-saveLayer clipped cutout replay must perform 0 Rust allocs, got {clipped_allocs}"
    );
}

#[test]
fn rounded_even_dashed_circle_uniform_all_around_no_seam() {
    let side = ResolvedSideBorder {
        width: 4.0,
        color: Rgba::WHITE,
        style: BorderStyle::Dashed,
    };
    let borders = ResolvedBoxBorders {
        sides: [side; 4],
        ring: None,
        dash: Some(DashPattern::rounded_even(10.0, 10.0)),
        follow_curve: false,
        stripe: None,
    };
    let dl = DisplayList {
        ops: vec![PaintOp::StrokeBoxBorders {
            rect: LayoutRect { x: 10.0, y: 10.0, width: 100.0, height: 100.0 },
            radius: 50.0,
            borders,
            shape: None,
            corner_curve: CornerCurve::Circular,
        }],
    };
    let mut surface = CpuSkiaSurface::new(120, 120).expect("cpu skia surface");
    surface
        .render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, None)
        .expect("render dashed circle");
    let mut buf = PixelBuffer::new(120, 120);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");

    // Sample 720 points along the centerline circle (center 60,60, radius 48.0; perimeter ~301.59,
    // period 20.0 -> exactly 15 evenly spaced dashes around the circumference).
    const SAMPLES: usize = 720;
    let mut lit = [false; SAMPLES];
    let mut lit_count = 0usize;
    for (i, slot) in lit.iter_mut().enumerate() {
        let theta = (i as f32 / SAMPLES as f32) * core::f32::consts::TAU;
        let x = (60.0 + 48.0 * theta.cos()).round() as u32;
        let y = (60.0 + 48.0 * theta.sin()).round() as u32;
        let (r, _, _) = buf.get_rgb(x, y).expect("sample in bounds");
        let on = r > 128;
        *slot = on;
        if on {
            lit_count += 1;
        }
    }

    // Rotate so index 0 starts right at a false->true transition (avoids splitting a run at seam).
    let start = (0..SAMPLES)
        .find(|&i| lit[i] && !lit[(i + SAMPLES - 1) % SAMPLES])
        .expect("dashed circle must contain both lit dashes and unlit gaps");

    let mut dash_lens = Vec::new();
    let mut gap_lens = Vec::new();
    let mut cur_state = lit[start];
    let mut cur_len = 0usize;
    for offset in 0..SAMPLES {
        let state = lit[(start + offset) % SAMPLES];
        if state == cur_state {
            cur_len += 1;
        } else {
            if cur_state {
                dash_lens.push(cur_len);
            } else {
                gap_lens.push(cur_len);
            }
            cur_state = state;
            cur_len = 1;
        }
    }
    if cur_state {
        dash_lens.push(cur_len);
    } else {
        gap_lens.push(cur_len);
    }

    assert_eq!(dash_lens.len(), 15, "expected 15 evenly distributed dashes: {dash_lens:?}");
    assert_eq!(gap_lens.len(), 15, "expected 15 evenly distributed gaps: {gap_lens:?}");
    let mean_dash = dash_lens.iter().sum::<usize>() as f32 / dash_lens.len() as f32;
    let mean_gap = gap_lens.iter().sum::<usize>() as f32 / gap_lens.len() as f32;
    for &d in &dash_lens {
        assert!(
            ((d as f32) - mean_dash).abs() <= mean_dash * 0.25 + 2.0,
            "non-uniform dash length {d} vs mean {mean_dash:.1} in {dash_lens:?}"
        );
    }
    for &g in &gap_lens {
        assert!(
            ((g as f32) - mean_gap).abs() <= mean_gap * 0.25 + 2.0,
            "non-uniform gap length {g} vs mean {mean_gap:.1} in {gap_lens:?}"
        );
    }
    let duty = lit_count as f32 / SAMPLES as f32;
    assert!(
        (0.38..=0.62).contains(&duty),
        "round-cap compensation must preserve ~50% visual duty cycle, got {duty:.3}"
    );
}

#[test]
fn reversed_css_shadow_z_order_and_border_style_none_zero_inset() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(220.0))
            .height(Length::points(120.0));
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::BLACK);

        // Box A at (10, 10, 40x40): two overlapping outer shadows.
        // Index 0 (RED) MUST paint ON TOP of Index 1 (BLUE) in CSS box-shadow order.
        let shadows_a = BoxShadows::new([
            BoxShadow {
                offset_x: 12.0,
                offset_y: 12.0,
                blur_radius: 0.0,
                spread_radius: 0.0,
                color: Rgba::rgb(255, 0, 0),
                inset: false,
            },
            BoxShadow {
                offset_x: 22.0,
                offset_y: 22.0,
                blur_radius: 0.0,
                spread_radius: 0.0,
                color: Rgba::rgb(0, 0, 255),
                inset: false,
            },
        ]);
        let box_a = tx.create();
        tx.edit::<Layout>(box_a)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(box_a)
            .background(Rgba::WHITE)
            .box_shadows(Some(&shadows_a));

        // Box B at (110, 10, 80x80): border_width = 12.0 with BorderStyle::None + crisp 6px
        // inset red shadow. Effective inset border width MUST be 0 (not 12!).
        let shadows_b = BoxShadows::new([BoxShadow {
            offset_x: 0.0,
            offset_y: 0.0,
            blur_radius: 0.0,
            spread_radius: 6.0,
            color: Rgba::rgb(220, 0, 0),
            inset: true,
        }]);
        let box_b = tx.create();
        tx.edit::<Layout>(box_b)
            .position(Position::Absolute)
            .inset_left(Length::points(110.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(box_b)
            .background(Rgba::WHITE)
            .border_width(12.0)
            .border_color(Rgba::rgb(0, 255, 0))
            .border_style(BorderStyle::None)
            .box_shadows(Some(&shadows_b));

        tx.set_children(NodeId::ROOT, &[box_a, box_b]);
        tx.commit_into(&mut changes);
    }

    let mut backend = make_backend(220.0, 120.0);
    backend.commit(&store, &changes).expect("commit");
    let mut buf = PixelBuffer::new(220, 120);
    backend.rasterize(&mut buf, ColorRgba::BLACK);

    // Box A shadow overlap at (55, 55) (inside shadow0 [22..62] and shadow1 [32..72], outside box [10..50]):
    // Index 0 RED paints ON TOP of Index 1 BLUE.
    assert_rgb_close(
        buf.get_rgb(55, 55).unwrap(),
        (255, 0, 0),
        2,
        "shadow index 0 must paint on top of shadow index 1",
    );
    // Shadow 1 tail outside shadow 0 at (66, 66) stays BLUE.
    assert_rgb_close(buf.get_rgb(66, 66).unwrap(), (0, 0, 255), 2, "shadow index 1 visible tail");

    // Box B with BorderStyle::None: inset shadow covers x=110..116 (NOT shifted inward by 12px!).
    assert_rgb_close(
        buf.get_rgb(112, 50).unwrap(),
        (220, 0, 0),
        2,
        "inset shadow must start at 0 border inset when BorderStyle::None",
    );
    assert_rgb_close(
        buf.get_rgb(124, 50).unwrap(),
        (255, 255, 255),
        2,
        "pixel at +14px must remain white (no 12px border inset shift)",
    );
}
