//! Integration tests verifying cropped Linear and Circular `<Gauge>` interior CPU-Skia pixels
//! across `0%` / `50%` / `100%` fill regions, custom `-20..120` range normalization, tint
//! overrides (`Ocean`, `Emerald`, `Amber`), inherited `Typography::color` when `tint: None`,
//! and bare-backend non-vacuity.

#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_gauge::{Gauge, GaugeStyle};
use nativeview_gauge_showcase::desktop::{
    GaugeFrame, WINDOW_HEIGHT, WINDOW_WIDTH, has_non_uniform_pixels, press_test_id,
    render_gauge_interior, run_headless_smoke,
};
use nativeview_gauge_showcase::{
    CIRCULAR_SIZE, GaugeParams, GaugeRange, GaugeStep, GaugeTint, LINEAR_HEIGHT, LINEAR_WIDTH,
    ShowcaseApp,
};
use nativeview_gauge_skia::GaugeSkiaSystem;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

fn rgb_at(frame: &GaugeFrame, x: u32, y: u32) -> (u8, u8, u8) {
    let idx = ((y * frame.width + x) * 4) as usize;
    (frame.rgba[idx], frame.rgba[idx + 1], frame.rgba[idx + 2])
}

#[test]
fn gauge_params_normalize_standard_and_custom_signed_ranges() {
    for step in GaugeStep::ALL {
        for range in [GaugeRange::Percent, GaugeRange::Thermal] {
            let params = GaugeParams {
                step,
                range,
                tint: GaugeTint::Ocean,
                capacity_style: false,
            };
            let frac = params.normalized_fraction();
            assert!(
                (frac - step.fraction()).abs() < 1e-6,
                "range {:?} step {:?} expected {}, got {frac}",
                range,
                step,
                step.fraction()
            );
            let val = params.build_value(GaugeStyle::Linear);
            assert!((val.normalized_fraction() - step.fraction()).abs() < 1e-6);
            assert!(!val.label.is_empty());
            assert!(!val.value_text.is_empty());
        }
    }
}

#[test]
fn skia_renders_exact_linear_and_circular_fill_regions_tints_and_inherited_color() {
    // 1. Non-vacuity check + full headless smoke report.
    let report = run_headless_smoke(None).expect("headless smoke should pass");
    assert_eq!(report.steps_verified, 3);
    assert!(report.tint_verified);
    assert!(report.inherited_verified);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(GaugeSkiaSystem);

    let mut frame_id = FrameId(1);
    // Commit initial default (50%) frame before pressing toolbar buttons.
    let _ = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )
    .expect("initial linear render");

    // 2. Linear & Circular fill-region exact pixel assertions across 0%, 50%, 100% (Ocean tint: rgb(56, 189, 248)).
    // Linear geometry: 280x24 -> bar at y in [8, 16), mid y=12; left sample x=40, right sample x=240.
    // Circular geometry: 140x140 -> cx=70, cy=70, stroke=12, radius=64 -> right ring (134, 70), left ring (6, 70).
    let lin_y = (LINEAR_HEIGHT as u32) / 2;
    let circ_mid = (CIRCULAR_SIZE as u32) / 2;
    let circ_right_x = (CIRCULAR_SIZE as u32) - 6;
    let circ_left_x = 6u32;

    // 0%: both sides of linear bar AND both sides of circular ring stay dim track (low B).
    press_test_id(&mut surface, GaugeStep::P0.test_id()).expect("step 0%");
    frame_id = frame_id.next();
    let lin_0 = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )
    .expect("linear 0%");
    let circ_0 = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-circular",
    )
    .expect("circular 0%");
    assert_eq!(lin_0.width, LINEAR_WIDTH as u32);
    assert_eq!(lin_0.height, LINEAR_HEIGHT as u32);
    assert_eq!(circ_0.width, CIRCULAR_SIZE as u32);
    assert_eq!(circ_0.height, CIRCULAR_SIZE as u32);

    let l0_left = rgb_at(&lin_0, 40, lin_y);
    let l0_right = rgb_at(&lin_0, 240, lin_y);
    assert!(
        l0_left.2 < 120 && l0_right.2 < 120,
        "linear 0% must have dim track on both halves: left={l0_left:?} right={l0_right:?}"
    );
    let c0_right = rgb_at(&circ_0, circ_right_x, circ_mid);
    let c0_left = rgb_at(&circ_0, circ_left_x, circ_mid);
    assert!(
        c0_right.2 < 120 && c0_left.2 < 120,
        "circular 0% must have dim track on both sides: right={c0_right:?} left={c0_left:?}"
    );

    // 50%: left half of linear bar filled bright cyan, right half dim track;
    //      right arc of circular ring filled bright cyan, left arc dim track.
    press_test_id(&mut surface, GaugeStep::P50.test_id()).expect("step 50%");
    frame_id = frame_id.next();
    let lin_50 = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )
    .expect("linear 50%");
    let circ_50 = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-circular",
    )
    .expect("circular 50%");

    let l50_left = rgb_at(&lin_50, 40, lin_y);
    let l50_right = rgb_at(&lin_50, 240, lin_y);
    assert!(
        l50_left.2 > 200 && l50_left.1 > 160,
        "linear 50% left half must be filled Ocean cyan: {l50_left:?}"
    );
    assert!(
        l50_right.2 < 120,
        "linear 50% right half must remain dim track: {l50_right:?}"
    );
    let c50_right = rgb_at(&circ_50, circ_right_x, circ_mid);
    let c50_left = rgb_at(&circ_50, circ_left_x, circ_mid);
    assert!(
        c50_right.2 > 200 && c50_right.1 > 160,
        "circular 50% right arc must be filled Ocean cyan: {c50_right:?}"
    );
    assert!(
        c50_left.2 < 120,
        "circular 50% left arc must remain dim track: {c50_left:?}"
    );

    // 100%: both halves of linear bar AND both sides of circular ring filled bright cyan.
    press_test_id(&mut surface, GaugeStep::P100.test_id()).expect("step 100%");
    frame_id = frame_id.next();
    let lin_100 = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )
    .expect("linear 100%");
    let circ_100 = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-circular",
    )
    .expect("circular 100%");

    let l100_left = rgb_at(&lin_100, 40, lin_y);
    let l100_right = rgb_at(&lin_100, 240, lin_y);
    assert!(
        l100_left.2 > 200 && l100_right.2 > 200,
        "linear 100% must fill both left and right halves: left={l100_left:?} right={l100_right:?}"
    );
    let c100_right = rgb_at(&circ_100, circ_right_x, circ_mid);
    let c100_left = rgb_at(&circ_100, circ_left_x, circ_mid);
    assert!(
        c100_right.2 > 200 && c100_left.2 > 200,
        "circular 100% must fill both right and left ring halves: right={c100_right:?} left={c100_left:?}"
    );

    // 3. Explicit tint overrides: Emerald (rgb(16, 185, 129)) and Amber (rgb(249, 115, 22)).
    press_test_id(&mut surface, GaugeTint::Emerald.test_id()).expect("Emerald tint");
    frame_id = frame_id.next();
    let lin_emerald = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )
    .expect("linear Emerald");
    let em_px = rgb_at(&lin_emerald, 40, lin_y);
    assert!(
        em_px.1 > 160 && em_px.0 < 50 && em_px.1 > em_px.2 + 30,
        "Emerald tint must paint green-dominant fill: {em_px:?}"
    );

    press_test_id(&mut surface, GaugeTint::Amber.test_id()).expect("Amber tint");
    frame_id = frame_id.next();
    let lin_amber = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )
    .expect("linear Amber");
    let am_px = rgb_at(&lin_amber, 40, lin_y);
    assert!(
        am_px.0 > 210 && am_px.1 > 90 && am_px.1 < 150 && am_px.2 < 50,
        "Amber tint must paint orange-dominant fill: {am_px:?}"
    );

    // 4. Inherited tint (`Gauge::tint == None`): must inherit ancestor `INHERITED_TEXT_COLOR`
    //    `rgb(250, 204, 21)` (warm yellow-gold: high R, high G, low B) on BOTH Linear and Circular!
    press_test_id(&mut surface, GaugeTint::Inherited.test_id()).expect("Inherited tint");
    frame_id = frame_id.next();
    let lin_inherited = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-linear",
    )
    .expect("linear Inherited");
    let circ_inherited = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-circular",
    )
    .expect("circular Inherited");

    let lin_node = surface
        .store()
        .get_by_test_id("showcase-gauge-linear")
        .expect("linear node");
    assert_eq!(
        surface
            .store()
            .try_row::<Gauge>(lin_node)
            .expect("Gauge row")
            .tint(),
        None,
        "Inherited mode must write Gauge::tint = None"
    );

    let inh_lin_px = rgb_at(&lin_inherited, 40, lin_y);
    assert!(
        inh_lin_px.0 > 220 && inh_lin_px.1 > 180 && inh_lin_px.2 < 60,
        "Linear gauge with tint=None must inherit ancestor Typography::color gold: {inh_lin_px:?}"
    );
    let inh_circ_px = rgb_at(&circ_inherited, circ_right_x, circ_mid);
    assert!(
        inh_circ_px.0 > 220 && inh_circ_px.1 > 180 && inh_circ_px.2 < 60,
        "Circular gauge with tint=None must inherit ancestor Typography::color gold: {inh_circ_px:?}"
    );

    // 5. Custom thermal range `-20..120` updates stored bounds, label, and centered circular value_text.
    press_test_id(&mut surface, GaugeStep::P50.test_id()).expect("step 50%");
    press_test_id(&mut surface, "toggle-range-btn").expect("toggle thermal range");
    frame_id = frame_id.next();
    let circ_thermal = render_gauge_interior(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        "showcase-gauge-circular",
    )
    .expect("circular thermal");
    assert!(has_non_uniform_pixels(&circ_thermal.rgba));
    let circ_node = surface
        .store()
        .get_by_test_id("showcase-gauge-circular")
        .expect("circular node");
    let row = surface
        .store()
        .try_row::<Gauge>(circ_node)
        .expect("circular Gauge row");
    assert_eq!(row.min(), -20.0);
    assert_eq!(row.max(), 120.0);
    assert_eq!(row.value(), 50.0);
    assert_eq!(row.label(), "Core Temperature");
    assert_eq!(row.value_text(), "50°C");
}
