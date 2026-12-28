//! Comprehensive tests for floating concentric sheets / rounded drawers (`geometry.rs`),
//! floating slide travel (`edge_inset_px`), floating dock morphing (`for_open_floating_edge` &
//! `morph_frame_with_open_radii`), and display-corner-aware `SheetPresenterState`.

use nativeview_abi::{DisplayCornerRadii, EdgeInsets};
use nativeview_physics::SpringState;
use nativeview_tables::LayoutDirection;
use nativeview_tables::shape::{CornerKind, CornerSpec};
use nativeview_tables::tables::Side;

use super::*;

#[test]
fn drawer_spring_is_fitted_ios26_overdamped_and_settles_cleanly() {
    let sp = drawer_spring();
    assert_eq!(sp.stiffness, 400.0);
    assert_eq!(sp.damping, 42.0);
    assert_eq!(sp.mass, 1.0);
    // zeta = 42 / (2 * sqrt(400)) = 1.05 -> strictly >= 1.0, zero overshoot.
    assert!((sp.damping_ratio() - 1.05).abs() < 1e-4);

    let mut s = SpringState::new(0.0, 1.0);
    let mut prev = 0.0f32;
    let mut settled = false;
    for _ in 0..180 {
        let done = s.step(&sp, 1.0 / 60.0);
        assert!(
            s.value >= prev - 1e-6 && s.value <= 1.0 + 1e-5,
            "drawer_spring must advance monotonically without overshoot: prev={prev}, cur={}",
            s.value
        );
        prev = s.value;
        if done {
            settled = true;
            break;
        }
    }
    assert!(settled, "drawer_spring must settle cleanly within 3s");
    assert_eq!(s.value, 1.0);
    assert_eq!(s.velocity, 0.0);
}

#[test]
fn sheet_geometry_style_defaults_and_sanitization() {
    assert_eq!(SheetGeometryStyle::default(), SheetGeometryStyle::Flush);
    assert!(!SheetGeometryStyle::Flush.is_floating());
    assert_eq!(SheetGeometryStyle::Flush.edge_inset_px(), 0.0);

    let fl = SheetGeometryStyle::floating();
    assert!(fl.is_floating());
    assert_eq!(
        fl.edge_inset_px(),
        SheetGeometryStyle::DEFAULT_FLOATING_INSET_PX
    );
    assert_eq!(fl.edge_inset_px(), 8.0);

    assert_eq!(
        SheetGeometryStyle::floating_with_inset(12.0).edge_inset_px(),
        12.0
    );
    assert_eq!(
        SheetGeometryStyle::floating_with_inset(0.0).edge_inset_px(),
        0.0
    );
    assert_eq!(
        SheetGeometryStyle::floating_with_inset(-4.0).edge_inset_px(),
        0.0
    );
    assert_eq!(
        SheetGeometryStyle::floating_with_inset(f32::NAN).edge_inset_px(),
        0.0
    );
    assert_eq!(
        SheetGeometryStyle::floating_with_inset(f32::INFINITY).edge_inset_px(),
        0.0
    );
}

#[test]
fn resolve_sheet_corners_covers_flush_floating_devices_asymmetric_and_keyboard_lift() {
    let inner = 38.0;
    let fallback = 24.0;
    let sq = |r: f32| CornerSpec::new(r, CornerKind::Squircle);
    let rd = |r: f32| CornerSpec::new(r, CornerKind::Round);

    // 1. Flush across all 4 physical sides matches existing flush behavior regardless of display corners.
    let iphone17 = DisplayCornerRadii::uniform(62.0, true);
    for (side, expected) in [
        (
            Side::Bottom,
            [sq(inner), sq(inner), CornerSpec::SQUARE, CornerSpec::SQUARE],
        ),
        (
            Side::Top,
            [CornerSpec::SQUARE, CornerSpec::SQUARE, sq(inner), sq(inner)],
        ),
        (
            Side::Left,
            [CornerSpec::SQUARE, sq(inner), sq(inner), CornerSpec::SQUARE],
        ),
        (
            Side::Right,
            [sq(inner), CornerSpec::SQUARE, CornerSpec::SQUARE, sq(inner)],
        ),
    ] {
        let got = resolve_sheet_corners(SheetCornerResolutionInput {
            side,
            style: SheetGeometryStyle::Flush,
            display_corners: iphone17,
            inner_radius_px: inner,
            fallback_outer_radius_px: fallback,
            lifted_from_edge: false,
        });
        assert_eq!(got, expected, "Flush mismatch for {side:?}");
    }

    // 2. Floating on iPhone 17 Pro (62pt continuous, inset 8pt -> 54pt Squircle) across all 4 sides.
    for (side, expected) in [
        (Side::Bottom, [sq(38.0), sq(38.0), sq(54.0), sq(54.0)]),
        (Side::Top, [sq(54.0), sq(54.0), sq(38.0), sq(38.0)]),
        (Side::Left, [sq(54.0), sq(38.0), sq(38.0), sq(54.0)]),
        (Side::Right, [sq(38.0), sq(54.0), sq(54.0), sq(38.0)]),
    ] {
        let got = resolve_sheet_corners(SheetCornerResolutionInput {
            side,
            style: SheetGeometryStyle::floating(),
            display_corners: iphone17,
            inner_radius_px: inner,
            fallback_outer_radius_px: fallback,
            lifted_from_edge: false,
        });
        assert_eq!(
            got, expected,
            "iPhone 17 Pro Floating mismatch for {side:?}"
        );
    }

    // 3. Android Pixel (42dp circular, inset 8dp -> 34dp Round outer, 38dp Squircle inner).
    let pixel = DisplayCornerRadii::uniform(42.0, false);
    assert_eq!(
        resolve_sheet_corners(SheetCornerResolutionInput {
            side: Side::Bottom,
            style: SheetGeometryStyle::floating(),
            display_corners: pixel,
            inner_radius_px: inner,
            fallback_outer_radius_px: fallback,
            lifted_from_edge: false,
        }),
        [sq(38.0), sq(38.0), rd(34.0), rd(34.0)]
    );

    // 4. iPhone Duo asymmetric foldable cover ([8, 56, 56, 8] continuous):
    //    hinge side (8pt) clamps to 8pt floor, outer side (56pt) resolves to 48pt.
    let duo = DisplayCornerRadii::new(8.0, 56.0, 56.0, 8.0, true);
    assert_eq!(
        resolve_sheet_corners(SheetCornerResolutionInput {
            side: Side::Bottom,
            style: SheetGeometryStyle::floating(),
            display_corners: duo,
            inner_radius_px: inner,
            fallback_outer_radius_px: fallback,
            lifted_from_edge: false,
        }),
        [sq(38.0), sq(38.0), sq(48.0), sq(8.0)]
    );
    // RTL Leading -> Right side sits on the 56pt outer bezel -> both outer corners = 48pt.
    assert_eq!(
        resolve_sheet_corners(SheetCornerResolutionInput {
            side: SheetEdge::Leading.resolve(LayoutDirection::Rtl),
            style: SheetGeometryStyle::floating(),
            display_corners: duo,
            inner_radius_px: inner,
            fallback_outer_radius_px: fallback,
            lifted_from_edge: false,
        }),
        [sq(38.0), sq(48.0), sq(48.0), sq(38.0)]
    );
    // LTR Leading -> Left side sits on the 8pt hinge -> both outer corners = 8pt.
    assert_eq!(
        resolve_sheet_corners(SheetCornerResolutionInput {
            side: SheetEdge::Leading.resolve(LayoutDirection::Ltr),
            style: SheetGeometryStyle::floating(),
            display_corners: duo,
            inner_radius_px: inner,
            fallback_outer_radius_px: fallback,
            lifted_from_edge: false,
        }),
        [sq(8.0), sq(38.0), sq(38.0), sq(8.0)]
    );

    // 5. macOS (10pt / 16pt continuous) and Windows 11 (8pt circular) preserve 8pt rounded floor;
    //    tiny 5pt rounded display preserves 5pt (never larger than the display itself).
    for (dc, expected_outer) in [
        (DisplayCornerRadii::uniform(10.0, true), sq(8.0)),
        (DisplayCornerRadii::uniform(16.0, true), sq(8.0)),
        (DisplayCornerRadii::uniform(8.0, false), rd(8.0)),
        (DisplayCornerRadii::uniform(5.0, false), rd(5.0)),
        (DisplayCornerRadii::uniform(18.0, true), sq(10.0)), // iPad
    ] {
        let got = resolve_sheet_corners(SheetCornerResolutionInput {
            side: Side::Bottom,
            style: SheetGeometryStyle::floating(),
            display_corners: dc,
            inner_radius_px: inner,
            fallback_outer_radius_px: fallback,
            lifted_from_edge: false,
        });
        assert_eq!(got, [sq(inner), sq(inner), expected_outer, expected_outer]);
    }

    // 6. Square display (DisplayCornerRadii::ZERO): default uses fallback rounded Squircle;
    //    strict concentric keeps outer corners SQUARE.
    let square_in = SheetCornerResolutionInput {
        side: Side::Bottom,
        style: SheetGeometryStyle::floating(),
        display_corners: DisplayCornerRadii::ZERO,
        inner_radius_px: inner,
        fallback_outer_radius_px: fallback,
        lifted_from_edge: false,
    };
    assert_eq!(
        resolve_sheet_corners(square_in),
        [sq(inner), sq(inner), sq(fallback), sq(fallback)]
    );
    assert_eq!(
        resolve_strict_concentric_sheet_corners(square_in),
        [sq(inner), sq(inner), CornerSpec::SQUARE, CornerSpec::SQUARE]
    );
    // Strict concentric on Duo hinge (8 - 8 = 0) yields 0.0 Squircle on hinge, 48.0 on outer.
    assert_eq!(
        resolve_strict_concentric_sheet_corners(SheetCornerResolutionInput {
            side: Side::Bottom,
            style: SheetGeometryStyle::floating(),
            display_corners: duo,
            inner_radius_px: inner,
            fallback_outer_radius_px: fallback,
            lifted_from_edge: false,
        }),
        [sq(38.0), sq(38.0), sq(48.0), sq(0.0)]
    );

    // 7. Soft keyboard lift detaches bottom corners from the physical bezel -> fallback Squircle!
    assert_eq!(
        resolve_sheet_corners(SheetCornerResolutionInput {
            side: Side::Bottom,
            style: SheetGeometryStyle::floating(),
            display_corners: iphone17,
            inner_radius_px: inner,
            fallback_outer_radius_px: fallback,
            lifted_from_edge: true,
        }),
        [sq(38.0), sq(38.0), sq(fallback), sq(fallback)]
    );
}

#[test]
fn floating_edge_margins_and_safe_area_adjustment_cover_all_four_sides() {
    assert_eq!(
        floating_edge_margins(Side::Bottom, 8.0),
        (None, Some(8.0), Some(8.0), Some(8.0))
    );
    assert_eq!(
        floating_edge_margins(Side::Top, 8.0),
        (Some(8.0), Some(8.0), None, Some(8.0))
    );
    assert_eq!(
        floating_edge_margins(Side::Left, 8.0),
        (Some(8.0), None, Some(8.0), Some(8.0))
    );
    assert_eq!(
        floating_edge_margins(Side::Right, 8.0),
        (Some(8.0), Some(8.0), Some(8.0), None)
    );
    assert_eq!(
        floating_edge_margins(Side::Bottom, -5.0),
        (None, Some(0.0), Some(0.0), Some(0.0))
    );

    let safe = EdgeInsets {
        top: 59.0,
        right: 4.0,
        bottom: 34.0,
        left: 16.0,
    };
    assert_eq!(
        adjust_safe_area_for_inset(safe, Side::Bottom, 8.0),
        EdgeInsets {
            top: 59.0,
            right: 0.0,
            bottom: 26.0,
            left: 8.0
        }
    );
    assert_eq!(
        adjust_safe_area_for_inset(safe, Side::Top, 8.0),
        EdgeInsets {
            top: 51.0,
            right: 0.0,
            bottom: 34.0,
            left: 8.0
        }
    );
    assert_eq!(
        adjust_safe_area_for_inset(safe, Side::Left, 8.0),
        EdgeInsets {
            top: 51.0,
            right: 4.0,
            bottom: 26.0,
            left: 8.0
        }
    );
    assert_eq!(
        adjust_safe_area_for_inset(safe, Side::Right, 8.0),
        EdgeInsets {
            top: 51.0,
            right: 0.0,
            bottom: 26.0,
            left: 16.0
        }
    );
}

#[test]
fn floating_sheet_state_slide_travel_1_to_1_drag_mid_flight_catch_and_reduced_motion() {
    // 1. Closed at progress == 0.0: slide_offset_px == extent_px + 8.0 across all 4 RTL-aware edges.
    for edge in SheetEdge::ALL {
        for dir in [LayoutDirection::Ltr, LayoutDirection::Rtl] {
            let st = SheetState::new(edge, &[SheetDetent::Half], 0, 800.0)
                .with_spring(drawer_spring())
                .with_edge_inset_px(8.0);
            assert_eq!(st.edge_inset_px(), 8.0);
            assert!((st.slide_offset_px() - 408.0).abs() < 1e-3, "edge={edge:?}");
            let (tx, ty) = st.translate_xy(dir);
            let (ux, uy) = edge.dismiss_unit_vector(dir);
            assert!((tx - ux * 408.0).abs() < 1e-3);
            assert!((ty - uy * 408.0).abs() < 1e-3);
        }
    }

    // 2. Open at progress == 1.0: slide_offset_px == 0.0.
    let mut st = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Half], 0, 800.0)
        .with_spring(drawer_spring())
        .with_edge_inset_px(8.0)
        .with_open_immediate(true);
    assert_eq!(st.slide_offset_px(), 0.0);

    // 3. 1:1 drag scrubbing below lowest detent: dragging down by `dy` slides by exact `dy`.
    st.begin_drag(true);
    for dy in [40.0f32, 100.0, 204.0, 350.0, 408.0] {
        let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, dy, 0.0);
        assert!(
            (st.slide_offset_px() - dy).abs() < 1e-3,
            "1:1 floating drag failed for dy={dy}: slide_offset_px={}",
            st.slide_offset_px()
        );
    }
    assert_eq!(st.progress(), 0.0);

    // 4. Rubber-band overscroll upward past max detent works cleanly.
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, -120.0, 0.0);
    assert_eq!(st.progress(), 1.0);
    assert!(st.slide_offset_px() < 0.0 && st.slide_offset_px() > -120.0);

    // 5. Mid-flight catch & reversal while closing has zero jump and smooth velocity handoff.
    let _ = st.end_drag_2d(LayoutDirection::Ltr, 0.0, 0.0, false);
    st.close(true, 600.0);
    for _ in 0..8 {
        let _ = st.step(1.0 / 60.0);
    }
    let caught_p = st.progress();
    let caught_slide = st.slide_offset_px();
    assert!(caught_p > 0.05 && caught_p < 0.95, "caught_p={caught_p}");
    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 0.0, 0.0);
    assert!(
        (st.progress() - caught_p).abs() < 1e-4
            && (st.slide_offset_px() - caught_slide).abs() < 1e-2,
        "mid-flight catch must not jump: before=({caught_p}, {caught_slide}), after=({}, {})",
        st.progress(),
        st.slide_offset_px()
    );
    // Pulling back upward by 60px reduces slide_offset_px by exact 60px (clamped to 0 if reaching top).
    let pull = caught_slide.min(60.0);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, -pull, 0.0);
    assert!(
        (st.slide_offset_px() - (caught_slide - pull)).abs() < 1e-2,
        "1:1 mid-flight reversal mismatch: expected {}, got {}",
        caught_slide - pull,
        st.slide_offset_px()
    );
    let outcome = st.end_drag_2d(LayoutDirection::Ltr, 0.0, -900.0, true);
    assert!(matches!(outcome, SheetSnapOutcome::Snapped { .. }));
    for _ in 0..180 {
        if !st.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(st.lifecycle(), SheetLifecycleState::Open);
    assert_eq!(st.slide_offset_px(), 0.0);

    // 6. Reduced motion suppresses slide travel even when edge_inset_px > 0.
    st.set_reduced_motion(true);
    st.close(true, 0.0);
    let _ = st.step(0.06);
    assert_eq!(st.slide_offset_px(), 0.0);
    assert_eq!(st.translate_xy(LayoutDirection::Ltr), (0.0, 0.0));
}

#[test]
fn floating_dock_rect_and_morph_frame_with_open_radii_cover_all_four_sides() {
    // Bottom: inset left, right, bottom by 8px.
    let b = SheetDockRect::for_open_floating_edge(Side::Bottom, 390.0, 844.0, 400.0, 8.0, 38.0);
    assert_eq!(b, SheetDockRect::new(8.0, 436.0, 374.0, 400.0, 38.0));

    // Top: inset left, right, top by 8px.
    let t = SheetDockRect::for_open_floating_edge(Side::Top, 390.0, 844.0, 300.0, 8.0, 38.0);
    assert_eq!(t, SheetDockRect::new(8.0, 8.0, 374.0, 300.0, 38.0));

    // Left: inset top, bottom, left by 8px.
    let l = SheetDockRect::for_open_floating_edge(Side::Left, 1200.0, 800.0, 320.0, 8.0, 38.0);
    assert_eq!(l, SheetDockRect::new(8.0, 8.0, 320.0, 784.0, 38.0));

    // Right: inset top, bottom, right by 8px.
    let r = SheetDockRect::for_open_floating_edge(Side::Right, 1200.0, 800.0, 320.0, 8.0, 38.0);
    assert_eq!(r, SheetDockRect::new(872.0, 8.0, 320.0, 784.0, 38.0));

    // Morph a floating concentric drawer (iPhone 17 Pro [38, 38, 54, 54]) into a floating dock
    // pill that shares the exact 8px bottom inset (must NOT zero out the pill's bottom corners!).
    let mut st = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Half], 0, 844.0)
        .with_dockable(true)
        .with_edge_inset_px(8.0)
        .with_open_immediate(true);
    let open_radii = [38.0, 38.0, 54.0, 54.0];
    let dock_rect = SheetDockRect::new(16.0, 784.0, 358.0, 52.0, 26.0); // bottom = 836 == b.y + b.height!
    st.set_dock_extent_px(dock_rect.height);

    // Drag halfway down -> progress = 0.5.
    st.begin_drag(true);
    let half_travel = (st.min_extent_px() - dock_rect.height) * 0.5;
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, half_travel, 0.0);
    assert!((st.progress() - 0.5).abs() < 1e-2);

    let mid = st
        .morph_frame_with_open_radii(LayoutDirection::Ltr, b, dock_rect, open_radii)
        .expect("floating concentric morph frame");
    // Top corners: lerp(26, 38, 0.5) = 32; bottom corners: lerp(26, 54, 0.5) = 40 (NOT 13!).
    assert!(
        (mid.corner_radii[0] - 32.0).abs() < 0.5,
        "tl={}",
        mid.corner_radii[0]
    );
    assert!(
        (mid.corner_radii[1] - 32.0).abs() < 0.5,
        "tr={}",
        mid.corner_radii[1]
    );
    assert!(
        (mid.corner_radii[2] - 40.0).abs() < 0.5,
        "br={}",
        mid.corner_radii[2]
    );
    assert!(
        (mid.corner_radii[3] - 40.0).abs() < 0.5,
        "bl={}",
        mid.corner_radii[3]
    );

    // Reduced motion preserves exact open_radii at open_rect.
    st.set_reduced_motion(true);
    let rm = st
        .morph_frame_with_open_radii(LayoutDirection::Ltr, b, dock_rect, open_radii)
        .expect("reduced motion morph frame");
    assert!(!rm.morphing);
    assert_eq!(rm.corner_radii, open_radii);
}

#[test]
fn presenter_evaluate_with_display_corners_morphs_from_hardware_bezel_to_card_radius() {
    let mut presenter = SheetPresenterState::new(PresenterEffectConfig::CARD);
    let iphone17 = DisplayCornerRadii::uniform(62.0, true);

    // 1. Idle (progress == 0.0) remains completely idle.
    assert_eq!(
        presenter.evaluate_with_display_corners(false, iphone17),
        PresenterTransform::IDLE
    );

    // 2. iPhone 17 Pro (62pt -> 16pt): starts near 62pt at p=0.01 (no jump from 0.16pt!).
    let tok = presenter.register(Side::Bottom, 0.01, None);
    let start = presenter.evaluate_with_display_corners(false, iphone17);
    assert!(start.active);
    assert!(start.continuous_corners);
    let expected_start = 62.0 + (16.0 - 62.0) * 0.01;
    for r in start.corner_radii {
        assert!(
            (r - expected_start).abs() < 1e-2,
            "start r={r}, expected={expected_start}"
        );
    }
    assert!((start.corner_radius_px - expected_start).abs() < 1e-2);

    // Midpoint p=0.5: halfway between 62 and 16 -> 39pt.
    presenter.update(tok, Side::Bottom, 0.5, None);
    let mid = presenter.evaluate_with_display_corners(false, iphone17);
    assert_eq!(mid.corner_radii, [39.0; 4]);
    assert_eq!(mid.corner_radius_px, 39.0);

    // Fully open p=1.0: reaches card radius 16pt.
    presenter.update(tok, Side::Bottom, 1.0, None);
    let full = presenter.evaluate_with_display_corners(false, iphone17);
    assert_eq!(full.corner_radii, [16.0; 4]);
    assert_eq!(full.corner_radius_px, 16.0);

    // 3. Asymmetric iPhone Duo corners ([8, 56, 56, 8]) interpolate independently per corner!
    let duo = DisplayCornerRadii::new(8.0, 56.0, 56.0, 8.0, true);
    presenter.update(tok, Side::Bottom, 0.5, None);
    let duo_mid = presenter.evaluate_with_display_corners(false, duo);
    assert_eq!(duo_mid.corner_radii, [12.0, 36.0, 36.0, 12.0]);
    assert_eq!(duo_mid.corner_radius_px, 36.0);
    assert!(duo_mid.continuous_corners);

    // 4. Android Pixel circular corners set continuous_corners = false.
    let pixel = DisplayCornerRadii::uniform(42.0, false);
    let px_mid = presenter.evaluate_with_display_corners(false, pixel);
    assert_eq!(px_mid.corner_radii, [29.0; 4]);
    assert!(!px_mid.continuous_corners);

    // 5. Square display preserves exact 0 -> target_r interpolation and continuous_corners = true.
    let sq_mid = presenter.evaluate_with_display_corners(false, DisplayCornerRadii::ZERO);
    assert_eq!(sq_mid, presenter.evaluate(false));
    assert_eq!(sq_mid.corner_radii, [8.0; 4]);
    assert!(sq_mid.continuous_corners);

    // 6. PresenterEffectConfig::NONE (target_r == 0) never rounds the screen even on iPhone.
    presenter.update(tok, Side::Bottom, 0.5, Some(PresenterEffectConfig::NONE));
    let none_tf = presenter.evaluate_with_display_corners(false, iphone17);
    assert_eq!(none_tf.corner_radii, [0.0; 4]);
    assert_eq!(none_tf.corner_radius_px, 0.0);

    // 7. Reduced motion suppresses all corner rounding while preserving dim alpha.
    presenter.update(tok, Side::Bottom, 1.0, Some(PresenterEffectConfig::CARD));
    let rm_tf = presenter.evaluate_with_display_corners(true, iphone17);
    assert_eq!(rm_tf.corner_radii, [0.0; 4]);
    assert_eq!(rm_tf.corner_radius_px, 0.0);
    assert_eq!(rm_tf.scale, 1.0);
    assert!(rm_tf.dim_alpha > 0.3);
}

#[test]
fn extra_extent_px_clears_viewport_at_progress_zero_and_preserves_1_to_1_drag() {
    let mut st = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Px(300.0)], 0, 635.0)
        .with_spring(drawer_spring())
        .with_edge_inset_px(8.0)
        .with_extra_extent_px(94.0);
    assert_eq!(st.extra_extent_px(), 94.0);
    // At progress == 0.0, offscreen travel equals extent (300) + extra (94) + inset (8) = 402px
    // (zero 94px peek above Safari's toolbar!).
    assert!((st.slide_offset_px() - 402.0).abs() < 1e-3);
    assert_eq!(st.translate_xy(LayoutDirection::Ltr), (0.0, 402.0));

    // Non-finite or negative extra_extent_px sanitizes to 0.0.
    st.set_extra_extent_px(-12.0);
    assert_eq!(st.extra_extent_px(), 0.0);
    st.set_extra_extent_px(f32::NAN);
    assert_eq!(st.extra_extent_px(), 0.0);
    st.set_extra_extent_px(f32::INFINITY);
    assert_eq!(st.extra_extent_px(), 0.0);

    // 1:1 drag scrubbing below lowest detent tracks full 402px travel seamlessly.
    st.set_extra_extent_px(94.0);
    st.open_at(0, false);
    assert_eq!(st.slide_offset_px(), 0.0);
    st.begin_drag(true);
    for dy in [40.0f32, 150.0, 300.0, 402.0] {
        let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, dy, 0.0);
        assert!(
            (st.slide_offset_px() - dy).abs() < 1e-2,
            "1:1 extra_extent drag mismatch at dy={dy}: slide_offset_px={}",
            st.slide_offset_px()
        );
    }
    assert_eq!(st.progress(), 0.0);
}

#[test]
fn multi_detent_mid_flight_catch_has_zero_teleport_discontinuity() {
    let mut st = SheetState::new(
        SheetEdge::Bottom,
        &[SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
        1, // Half = 400px (Peek = 200px, Full = 736px)
        800.0,
    )
    .with_spring(drawer_spring())
    .with_edge_inset_px(8.0)
    .with_open_immediate(true);

    // 1. Catch mid-close from Half (400px) at progress ~ 0.75: 1px downward drag keeps extent at
    //    Half (zero bottom/footer jump), decreases progress monotonically by 1/408, and dragging
    //    upward past fully-open transitions smoothly into Half -> Full expansion.
    st.close(true, 0.0);
    for _ in 0..120 {
        let _ = st.step(0.002);
        if st.progress() <= 0.75 {
            break;
        }
    }
    let p_before = st.progress();
    let slide_before = st.slide_offset_px();
    let visible_before = st.extent_px() - slide_before;
    assert!(
        (p_before - 0.75).abs() < 0.03,
        "expected progress near 0.75, got {p_before}"
    );
    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 1.0, 0.0);
    let visible_after = st.extent_px() - st.slide_offset_px();
    assert!(
        (st.extent_px() - 400.0).abs() < 1e-4,
        "extent must stay Half (400px), got {}",
        st.extent_px()
    );
    assert!(
        (st.progress() - (p_before - 1.0 / 408.0)).abs() < 1e-4,
        "progress must decrease monotonically by 1/408: before={p_before}, after={}",
        st.progress()
    );
    assert!(
        ((visible_before - visible_after) - 1.0).abs() <= 1e-2,
        "1px drag mid-flight catch must move 1px without teleporting: before={visible_before}, after={visible_after}"
    );
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, -(slide_before + 100.0), 0.0);
    assert_eq!(st.progress(), 1.0);
    assert!(
        (st.extent_px() - 500.0).abs() < 0.5,
        "pulling past fully-open must transition seamlessly into Half->Full expansion, got {}",
        st.extent_px()
    );
    let _ = st.end_drag(0.0, false);

    // 2. Catch below Peek (Half @ progress ~ 0.25): 1px downward drag keeps extent at Half and
    //    decreases progress monotonically by 1/408 without jumping up toward Peek.
    st.open_at(1, false);
    st.close(true, 0.0);
    for _ in 0..400 {
        let _ = st.step(0.002);
        if st.progress() <= 0.25 {
            break;
        }
    }
    let p_low = st.progress();
    let low_before = st.extent_px() - st.slide_offset_px();
    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 1.0, 0.0);
    let low_after = st.extent_px() - st.slide_offset_px();
    assert!(
        (st.extent_px() - 400.0).abs() < 1e-4,
        "extent must stay Half (400px), got {}",
        st.extent_px()
    );
    assert!(
        (st.progress() - (p_low - 1.0 / 408.0)).abs() < 1e-4,
        "progress must decrease monotonically below Peek: before={p_low}, after={}",
        st.progress()
    );
    assert!(
        ((low_before - low_after) - 1.0).abs() <= 1e-2,
        "1px drag mid-flight catch below Peek must stay continuous: before={low_before}, after={low_after}"
    );
    let _ = st.end_drag(0.0, false);

    // 3. Immediate handle tap/cancel mid-close from Full@0.6 uses edge_total_slide_travel_px()
    //    (736 - 0.4 * 744 = 438.4px -> snaps to Half, not back to Full).
    st.open_at(2, false);
    st.close(true, 0.0);
    for _ in 0..200 {
        let _ = st.step(0.002);
        if st.progress() <= 0.60 {
            break;
        }
    }
    assert!(
        (st.progress() - 0.60).abs() < 0.03,
        "expected Full progress ~0.60, got {}",
        st.progress()
    );
    st.begin_drag(true);
    let outcome = st.end_drag(0.0, true);
    assert!(
        matches!(
            outcome,
            SheetSnapOutcome::Snapped {
                index: 1,
                detent: SheetDetent::Half,
                ..
            }
        ),
        "immediate handle tap mid-close from Full@0.6 must snap to Half, got {outcome:?}"
    );
}

#[test]
fn max_extent_cap_px_eliminates_keyboard_drag_dead_zone_and_scales_dismiss_threshold() {
    let mut st = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Full], 0, 852.0)
        .with_spring(drawer_spring())
        .with_edge_inset_px(8.0)
        .with_max_extent_cap_px(Some(441.0))
        .with_open_immediate(true);

    assert_eq!(st.max_extent_cap_px(), Some(441.0));
    assert!((st.detent_px(0) - 441.0).abs() < 1e-3);
    assert!((st.extent_px() - 441.0).abs() < 1e-3);

    // 1:1 drag movement starts on pixel 1 (zero 343px dead zone!).
    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 1.0, 0.0);
    assert!(
        (st.slide_offset_px() - 1.0).abs() < 1e-3,
        "pixel-1 slide={}",
        st.slide_offset_px()
    );
    assert!((st.progress() - (1.0 - 1.0 / 449.0)).abs() < 1e-4);

    // Dismiss threshold scales to visible 441px + 8px = 449px height (>224.5px dismisses cleanly).
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 230.0, 0.0);
    assert!(st.progress() < 0.5, "progress={}", st.progress());
    assert_eq!(st.end_drag(0.0, false), SheetSnapOutcome::Dismissed);

    // Clearing cap restores Full (852 * 0.92 = 783.84px); non-finite/non-positive sanitize cleanly.
    st.open_at(0, false);
    st.set_max_extent_cap_px(Some(f32::NAN));
    assert_eq!(st.max_extent_cap_px(), None);
    assert!((st.extent_px() - 852.0 * 0.92).abs() < 0.5);
    st.set_max_extent_cap_px(Some(12.0));
    assert_eq!(st.max_extent_cap_px(), Some(MIN_SHEET_EXTENT_PX));
}

#[test]
fn unmeasured_viewport_sorts_distinct_semantic_detents_and_reports_fallback_extent() {
    let st = SheetState::new(
        SheetEdge::Bottom,
        &[
            SheetDetent::Half,
            SheetDetent::Full,
            SheetDetent::Peek,
            SheetDetent::Px(400.0),
        ],
        0,
        0.0,
    );
    assert!(!st.has_measured_viewport());
    assert_eq!(st.viewport_extent(), 800.0);
    assert_eq!(
        st.detents(),
        &[
            SheetDetent::Peek,
            SheetDetent::Half,
            SheetDetent::Px(400.0),
            SheetDetent::Full
        ]
    );
    assert!((st.min_extent_px() - 200.0).abs() < 1e-3);
    assert!((st.max_extent_px() - 736.0).abs() < 1e-3);
}

#[test]
fn idle_sheet_presenter_omits_overflow_hidden_and_skips_noop_signal_updates() {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_reactive::create_effect;
    use nativeview_tables::TestIdExt;
    use nativeview_tables::tables::{Overflow, Visual};
    use nativeview_view::{AnyView, LazyChildren, Node, ReactiveSurface};

    let ctx_slot: Rc<Cell<Option<SheetPresenterContext>>> = Rc::new(Cell::new(None));
    let effect_runs = Rc::new(Cell::new(0u32));
    let ctx_cap = Rc::clone(&ctx_slot);
    let runs_cap = Rc::clone(&effect_runs);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctx_c = Rc::clone(&ctx_cap);
        let runs_c = Rc::clone(&runs_cap);
        SheetPresenter::builder()
            .test_id("idle-presenter")
            .children(AnyView::new(Node::new().child(LazyChildren(move || {
                let ctx = use_sheet_presenter().expect("presenter context");
                if ctx_c.get().is_none() {
                    ctx_c.set(Some(ctx));
                    let runs_eff = Rc::clone(&runs_c);
                    create_effect(move || {
                        let _ = ctx.transform();
                        runs_eff.set(runs_eff.get() + 1);
                    });
                }
            }))))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // 1. Idle presenter outer container must NOT set Overflow::Hidden (keeps position: sticky working).
    let outer_id = surface
        .store()
        .get_by_test_id("idle-presenter-backdrop")
        .expect("presenter backdrop mounted");
    let idle_vis = surface.store().try_row::<Visual>(outer_id);
    assert!(
        idle_vis.is_none_or(
            |v| v.overflow_x() != Overflow::Hidden && v.overflow_y() != Overflow::Hidden
        )
    );

    // 2. Registering an active sheet turns Overflow::Hidden ON.
    let ctx = ctx_slot.get().expect("captured presenter context");
    let tok = surface.run_in_runtime(|| ctx.register(Side::Bottom, 0.5, None));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    let active_vis = surface.store().try_row::<Visual>(outer_id).unwrap();
    assert_eq!(active_vis.overflow_x(), Overflow::Hidden);
    assert_eq!(active_vis.overflow_y(), Overflow::Hidden);

    // 3. No-op update with identical (side, progress, effect) must NOT bump signal or re-run effects.
    let runs_before_noop = effect_runs.get();
    surface.run_in_runtime(|| ctx.update(tok, Side::Bottom, 0.5, None));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(
        effect_runs.get(),
        runs_before_noop,
        "no-op SheetPresenterContext::update must not trigger subscriber re-runs"
    );

    // 4. Genuine progress change notifies subscribers, and unregistering clears Overflow::Hidden.
    surface.run_in_runtime(|| ctx.update(tok, Side::Bottom, 0.75, None));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert!(effect_runs.get() > runs_before_noop);

    surface.run_in_runtime(|| ctx.unregister(tok, false));
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    let restored_vis = surface.store().try_row::<Visual>(outer_id);
    assert!(
        restored_vis.is_none_or(
            |v| v.overflow_x() != Overflow::Hidden && v.overflow_y() != Overflow::Hidden
        )
    );
}

#[test]
fn floating_sheet_and_presenter_types_are_copy_zero_heap() {
    const fn assert_copy<T: Copy>() {}
    assert_copy::<SheetGeometryStyle>();
    assert_copy::<SheetCornerResolutionInput>();
    assert_copy::<SheetState>();
    assert_copy::<SheetDockRect>();
    assert_copy::<SheetMorphFrame>();
    assert_copy::<SheetPresenterState>();
    assert_copy::<PresenterTransform>();
}
