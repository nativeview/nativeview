//! Integration tests verifying cropped `<Chart>` interior CPU-Skia pixels across all 7
//! `ChartKind` visualizations, `Linear`/`Log10` Y-axis scaling, palette switching without
//! replacing `Chart::spec`, live data perturbation, bare-backend non-vacuity, and flat-word
//! `ChartSpec` / `ChartPalette` validation.

#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_charts::{AxisScale, Chart, ChartKind, ChartPalette, ChartSpec};
use nativeview_charts_showcase::desktop::{
    ChartFrame, WINDOW_HEIGHT, WINDOW_WIDTH, has_non_uniform_pixels, press_test_id,
    render_chart_interior, run_headless_smoke,
};
use nativeview_charts_showcase::{
    ALL_CHART_KINDS, CHART_HEIGHT, CHART_WIDTH, ChartParams, PalettePreset, ShowcaseApp,
    SpecMetrics, build_showcase_spec, kind_label, kind_test_id,
};
use nativeview_charts_skia::ChartSkiaSystem;
use nativeview_store::FlatResource;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

fn rgb_at(frame: &ChartFrame, x: u32, y: u32) -> (u8, u8, u8) {
    let idx = ((y * frame.width + x) * 4) as usize;
    (frame.rgba[idx], frame.rgba[idx + 1], frame.rgba[idx + 2])
}

fn count_diff_pixels(a: &ChartFrame, b: &ChartFrame) -> usize {
    assert_eq!(a.rgba.len(), b.rgba.len());
    let (a_px, _) = a.rgba.as_chunks::<4>();
    let (b_px, _) = b.rgba.as_chunks::<4>();
    a_px.iter().zip(b_px.iter()).filter(|(pa, pb)| pa != pb).count()
}

#[test]
fn every_chart_kind_validates_flat_words_across_scales_and_revisions() {
    for kind in ALL_CHART_KINDS {
        for y_scale in [AxisScale::Linear, AxisScale::Log10] {
            for revision in [0u32, 1u32, 2u32] {
                let spec = build_showcase_spec(&ChartParams {
                    kind,
                    y_scale,
                    revision,
                });
                assert_eq!(spec.kind, kind);
                if kind == ChartKind::Treemap {
                    for group in &spec.treemap_groups {
                        for item in &group.items {
                            assert_eq!(
                                item.detail,
                                format!("{:.0} KB", item.weight),
                                "treemap tile `{}` detail must match weight at rev {revision}",
                                item.label
                            );
                        }
                    }
                }
                let metrics = SpecMetrics::of(&spec);
                assert!(
                    metrics.point_count >= 5,
                    "kind {:?} must populate data points/tiles/cells, got {}",
                    kind,
                    metrics.point_count
                );

                let mut words = Vec::new();
                assert!(
                    spec.write_words(&mut words),
                    "kind {:?} rev {revision} must serialize flat ChartSpec words",
                    kind
                );
                assert!(
                    ChartSpec::validate(&words),
                    "kind {:?} rev {revision} emitted invalid flat ChartSpec words",
                    kind
                );
            }
        }
    }

    for palette_preset in PalettePreset::ALL {
        let mut words = Vec::new();
        assert!(palette_preset.palette().write_words(&mut words));
        assert!(ChartPalette::validate(&words));
    }
}

#[test]
fn skia_renders_all_seven_chart_kinds_distinctly_with_log10_palettes_and_data_updates() {
    // 1. Non-vacuous bare-backend check: without ChartSkiaSystem, cropped chart interior is blank.
    {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
        let mut bare_backend = SkiaBackend::new();
        let blank = render_chart_interior(
            &mut surface,
            &mut bare_backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render without ChartSkiaSystem");
        assert_eq!(blank.width, CHART_WIDTH as u32);
        assert_eq!(blank.height, CHART_HEIGHT as u32);
        assert!(
            !has_non_uniform_pixels(&blank.rgba),
            "cropped chart interior must stay uniform when ChartSkiaSystem is unregistered"
        );
    }

    // 2. Headless smoke covers all 7 kinds + Log10 + palette + data perturbation.
    let report = run_headless_smoke(None).expect("headless smoke should pass");
    assert_eq!(report.kinds_verified, ALL_CHART_KINDS.len());
    assert_eq!(report.distinct_kind_frames, ALL_CHART_KINDS.len());
    assert!(report.log10_updated);
    assert!(report.palette_updated);
    assert!(report.data_updated);

    // 3. Detailed per-kind, scale, palette, and dataset pixel verification.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ChartSkiaSystem);

    let mut frame_id = FrameId(1);
    let mut kind_frames = Vec::with_capacity(ALL_CHART_KINDS.len());
    for (idx, kind) in ALL_CHART_KINDS.into_iter().enumerate() {
        if idx > 0 {
            press_test_id(&mut surface, kind_test_id(kind)).expect("select chart kind");
            frame_id = frame_id.next();
        }
        let rendered = render_chart_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render chart kind");
        assert_eq!(rendered.width, CHART_WIDTH as u32);
        assert_eq!(rendered.height, CHART_HEIGHT as u32);
        assert!(
            has_non_uniform_pixels(&rendered.rgba),
            "kind `{}` must render non-blank pixels",
            kind_label(kind)
        );
        for (prev_idx, prev) in kind_frames.iter().enumerate() {
            let diff = count_diff_pixels(prev, &rendered);
            assert!(
                diff > 400,
                "kind `{}` must differ visibly from `{}` (diff={diff})",
                kind_label(kind),
                kind_label(ALL_CHART_KINDS[prev_idx])
            );
        }
        kind_frames.push(rendered);
    }

    // 4. Verify Linear <-> Log10 scale toggle visibly changes pixels across all Cartesian kinds.
    for cartesian in [
        ChartKind::Line,
        ChartKind::Area,
        ChartKind::Bar,
        ChartKind::StackedBar,
    ] {
        press_test_id(&mut surface, kind_test_id(cartesian)).expect("select cartesian kind");
        frame_id = frame_id.next();
        let linear = render_chart_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render linear");

        press_test_id(&mut surface, "toggle-scale-btn").expect("toggle to Log10");
        frame_id = frame_id.next();
        let log10 = render_chart_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render log10");

        let diff = count_diff_pixels(&linear, &log10);
        assert!(
            diff > 500,
            "Linear -> Log10 toggle on `{}` must visibly transform plotted geometry (diff={diff})",
            kind_label(cartesian)
        );

        // Toggle back to Linear for next kind check.
        press_test_id(&mut surface, "toggle-scale-btn").expect("toggle back to Linear");
        frame_id = frame_id.next();
        let restored = render_chart_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render restored linear");
        assert_eq!(
            restored.rgba,
            linear.rgba,
            "toggling Log10 -> Linear on `{}` must restore identical pixels",
            kind_label(cartesian)
        );
    }

    // 5. Palette switching (Dark -> Light -> Ocean) must change concrete rendered background
    //    colors WITHOUT replacing the `Chart::spec` flat resource handle.
    press_test_id(&mut surface, kind_test_id(ChartKind::Line)).expect("select Line");
    frame_id = frame_id.next();
    let dark = render_chart_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("render Dark");
    let chart_node = surface
        .store()
        .get_by_test_id("showcase-chart")
        .expect("showcase-chart node");
    let spec_handle_before = surface
        .store()
        .try_row::<Chart>(chart_node)
        .expect("Chart row")
        .spec();

    // Sample corner inside the chart's rounded rect background (top-right padding area).
    let dark_bg = rgb_at(&dark, CHART_WIDTH as u32 - 8, 8);
    assert!(
        dark_bg.0 < 30 && dark_bg.1 < 30 && dark_bg.2 < 35,
        "Dark palette background should be dark graphite, got {dark_bg:?}"
    );

    press_test_id(&mut surface, PalettePreset::Light.test_id()).expect("select Light palette");
    frame_id = frame_id.next();
    let light = render_chart_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("render Light");
    assert_eq!(
        surface
            .store()
            .try_row::<Chart>(chart_node)
            .expect("Chart row")
            .spec(),
        spec_handle_before,
        "switching palette to Light must not rebuild or replace Chart::spec"
    );
    let light_bg = rgb_at(&light, CHART_WIDTH as u32 - 8, 8);
    assert!(
        light_bg.0 > 235 && light_bg.1 > 235 && light_bg.2 > 235,
        "Light palette background should be crisp white, got {light_bg:?}"
    );

    press_test_id(&mut surface, PalettePreset::Ocean.test_id()).expect("select Ocean palette");
    frame_id = frame_id.next();
    let ocean = render_chart_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("render Ocean");
    assert_eq!(
        surface
            .store()
            .try_row::<Chart>(chart_node)
            .expect("Chart row")
            .spec(),
        spec_handle_before,
        "switching palette to Ocean must not rebuild or replace Chart::spec"
    );
    let ocean_bg = rgb_at(&ocean, CHART_WIDTH as u32 - 8, 8);
    assert!(
        ocean_bg.2 > ocean_bg.0 + 15,
        "Ocean palette background should be blue-tinted navy, got {ocean_bg:?}"
    );
    assert_ne!(dark.rgba, light.rgba);
    assert_ne!(light.rgba, ocean.rgba);
    assert_ne!(dark.rgba, ocean.rgba);

    // 6. Live dataset perturbation must update rendered pixels on Line, Treemap, and Heatmap.
    for kind in [ChartKind::Line, ChartKind::Treemap, ChartKind::Heatmap] {
        press_test_id(&mut surface, kind_test_id(kind)).expect("select kind for perturbation");
        frame_id = frame_id.next();
        let before = render_chart_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render before perturb");

        press_test_id(&mut surface, "perturb-data-btn").expect("perturb dataset");
        frame_id = frame_id.next();
        let after = render_chart_interior(
            &mut surface,
            &mut backend,
            frame_id,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
        )
        .expect("render after perturb");

        let diff = count_diff_pixels(&before, &after);
        assert!(
            diff > 300,
            "live data update on `{}` must visibly update chart pixels (diff={diff})",
            kind_label(kind)
        );
    }
}
