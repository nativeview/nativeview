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
    render_gauge_pair, run_headless_smoke,
};
use nativeview_gauge_showcase::{
    CIRCULAR_SIZE, GaugeParams, GaugeRange, GaugeStep, GaugeTint, LINEAR_HEIGHT, LINEAR_WIDTH,
    ShowcaseApp,
};
use nativeview_gauge_skia::GaugeSkiaSystem;
use nativeview_tables::TestIdExt;
use nativeview_view::ReactiveSurface;

fn rgb_at(frame: &GaugeFrame, x: u32, y: u32) -> (u8, u8, u8) {
    let [r, g, b, _] = frame.pixel(x, y);
    (r, g, b)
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
    assert!(report.range_verified);
    assert!(report.capacity_verified);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    backend.register_table_system(GaugeSkiaSystem);

    let mut frame_id = FrameId(1);
    // Commit initial default (50%) frame before pressing toolbar buttons.
    let _ = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("initial gauge pair render");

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
    let (lin_0, circ_0) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("0% gauge pair");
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
    let (lin_50, circ_50) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("50% gauge pair");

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
    let (lin_100, circ_100) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("100% gauge pair");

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
    let (lin_emerald, circ_emerald) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("Emerald gauge pair");
    let em_px = rgb_at(&lin_emerald, 40, lin_y);
    let em_circ_px = rgb_at(&circ_emerald, circ_right_x, circ_mid);
    assert!(
        em_px.1 > 160 && em_px.0 < 50 && em_px.1 > em_px.2 + 30,
        "Emerald tint must paint green-dominant linear fill: {em_px:?}"
    );
    assert!(
        em_circ_px.1 > 160 && em_circ_px.0 < 50 && em_circ_px.1 > em_circ_px.2 + 30,
        "Emerald tint must paint green-dominant circular fill: {em_circ_px:?}"
    );

    press_test_id(&mut surface, GaugeTint::Amber.test_id()).expect("Amber tint");
    frame_id = frame_id.next();
    let (lin_amber, circ_amber) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("Amber gauge pair");
    let am_px = rgb_at(&lin_amber, 40, lin_y);
    let am_circ_px = rgb_at(&circ_amber, circ_right_x, circ_mid);
    assert!(
        am_px.0 > 210 && am_px.1 > 90 && am_px.1 < 150 && am_px.2 < 50,
        "Amber tint must paint orange-dominant linear fill: {am_px:?}"
    );
    assert!(
        am_circ_px.0 > 210 && am_circ_px.1 > 90 && am_circ_px.1 < 150 && am_circ_px.2 < 50,
        "Amber tint must paint orange-dominant circular fill: {am_circ_px:?}"
    );

    // 4. Inherited tint (`Gauge::tint == None`): must inherit ancestor `INHERITED_TEXT_COLOR`
    //    `rgb(250, 204, 21)` (warm yellow-gold: high R, high G, low B) on BOTH Linear and Circular!
    press_test_id(&mut surface, GaugeTint::Inherited.test_id()).expect("Inherited tint");
    frame_id = frame_id.next();
    let (lin_inherited, circ_inherited) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("Inherited gauge pair");

    let lin_node = surface
        .store()
        .get_by_test_id("showcase-gauge-linear")
        .expect("linear node");
    let circ_node = surface
        .store()
        .get_by_test_id("showcase-gauge-circular")
        .expect("circular node");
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

    // 5. Custom thermal range `-20..120` updates stored bounds, label, and centered circular
    //    `value_text` pixels at the SAME tint (`Inherited`) across P50 (`50°C`), P0 (`-20°C`),
    //    and P100 (`120°C`).
    press_test_id(&mut surface, GaugeStep::P50.test_id()).expect("step 50% (Percent, Inherited)");
    frame_id = frame_id.next();
    let (_lin_percent_same_tint, circ_percent_same_tint) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("50% percent same tint");

    press_test_id(&mut surface, "toggle-range-btn").expect("toggle thermal range");
    frame_id = frame_id.next();
    let (_lin_thermal_50, circ_thermal) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("circular thermal 50%");
    assert!(has_non_uniform_pixels(&circ_thermal.rgba));
    assert_ne!(
        circ_thermal.rgba, circ_percent_same_tint.rgba,
        "switching 50% -> 50°C at identical tint and fill must change centered value_text pixels"
    );
    {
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

    press_test_id(&mut surface, GaugeStep::P0.test_id()).expect("thermal P0 (-20°C)");
    frame_id = frame_id.next();
    let (lin_thermal_0, circ_thermal_0) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("thermal 0%");
    {
        let row = surface
            .store()
            .try_row::<Gauge>(circ_node)
            .expect("circular Gauge row at thermal P0");
        assert_eq!(row.min(), -20.0);
        assert_eq!(row.max(), 120.0);
        assert_eq!(row.value(), -20.0);
        assert_eq!(row.value_text(), "-20°C");
    }
    let th0_lin_left = rgb_at(&lin_thermal_0, 40, lin_y);
    let th0_circ_right = rgb_at(&circ_thermal_0, circ_right_x, circ_mid);
    assert!(
        th0_lin_left.0 < 120 && th0_circ_right.0 < 120,
        "thermal -20°C (0%) must remain dim track: lin={th0_lin_left:?} circ={th0_circ_right:?}"
    );

    press_test_id(&mut surface, GaugeStep::P100.test_id()).expect("thermal P100 (120°C)");
    frame_id = frame_id.next();
    let (lin_thermal_100, circ_thermal_100) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("thermal 100%");
    {
        let row = surface
            .store()
            .try_row::<Gauge>(circ_node)
            .expect("circular Gauge row at thermal P100");
        assert_eq!(row.min(), -20.0);
        assert_eq!(row.max(), 120.0);
        assert_eq!(row.value(), 120.0);
        assert_eq!(row.value_text(), "120°C");
    }
    let th100_lin_right = rgb_at(&lin_thermal_100, 240, lin_y);
    let th100_circ_left = rgb_at(&circ_thermal_100, circ_left_x, circ_mid);
    assert!(
        th100_lin_right.0 > 220 && th100_lin_right.1 > 180 && th100_lin_right.2 < 60,
        "thermal 120°C (100%) linear right half must be filled gold: {th100_lin_right:?}"
    );
    assert!(
        th100_circ_left.0 > 220 && th100_circ_left.1 > 180 && th100_circ_left.2 < 60,
        "thermal 120°C (100%) circular left half must be filled gold: {th100_circ_left:?}"
    );

    // 6. Capacity style toggle transitions `Gauge::style()` to `CircularCapacity` / `LinearCapacity`
    //    with non-blank rendered frames.
    press_test_id(&mut surface, "toggle-capacity-btn").expect("toggle capacity style");
    frame_id = frame_id.next();
    let (lin_cap, circ_cap) = render_gauge_pair(
        &mut surface,
        &mut backend,
        frame_id,
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
    )
    .expect("capacity style gauge pair");
    assert!(has_non_uniform_pixels(&lin_cap.rgba));
    assert!(has_non_uniform_pixels(&circ_cap.rgba));
    assert_eq!(
        surface
            .store()
            .try_row::<Gauge>(lin_node)
            .expect("linear Gauge row")
            .style(),
        GaugeStyle::LinearCapacity
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Gauge>(circ_node)
            .expect("circular Gauge row")
            .style(),
        GaugeStyle::CircularCapacity
    );
}
