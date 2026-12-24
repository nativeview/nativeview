//! Comprehensive tests for edge-anchored [`SheetState`], [`SheetEdge`] RTL resolution,
//! [`SheetDetent`] sizing, rubber-band overscroll, velocity projection, scroll handoff,
//! [`SheetPresenterState`] stacked transforms, reduced motion, and zero-alloc hot paths.

use nativeview_tables::tables::Side;
use nativeview_tables::LayoutDirection;

use super::*;

#[test]
fn sheet_edge_resolves_ltr_and_rtl_and_dismiss_vectors() {
    assert_eq!(SheetEdge::Bottom.resolve(LayoutDirection::Ltr), Side::Bottom);
    assert_eq!(SheetEdge::Bottom.resolve(LayoutDirection::Rtl), Side::Bottom);
    assert_eq!(SheetEdge::Top.resolve(LayoutDirection::Ltr), Side::Top);
    assert_eq!(SheetEdge::Top.resolve(LayoutDirection::Rtl), Side::Top);
    assert_eq!(SheetEdge::Leading.resolve(LayoutDirection::Ltr), Side::Left);
    assert_eq!(SheetEdge::Leading.resolve(LayoutDirection::Rtl), Side::Right);
    assert_eq!(SheetEdge::Trailing.resolve(LayoutDirection::Ltr), Side::Right);
    assert_eq!(SheetEdge::Trailing.resolve(LayoutDirection::Rtl), Side::Left);

    // Dismiss vectors point toward the anchored viewport edge.
    assert_eq!(SheetEdge::Bottom.dismiss_unit_vector(LayoutDirection::Ltr), (0.0, 1.0));
    assert_eq!(SheetEdge::Top.dismiss_unit_vector(LayoutDirection::Ltr), (0.0, -1.0));
    assert_eq!(SheetEdge::Leading.dismiss_unit_vector(LayoutDirection::Ltr), (-1.0, 0.0));
    assert_eq!(SheetEdge::Leading.dismiss_unit_vector(LayoutDirection::Rtl), (1.0, 0.0));
    assert_eq!(SheetEdge::Trailing.dismiss_unit_vector(LayoutDirection::Ltr), (1.0, 0.0));
    assert_eq!(SheetEdge::Trailing.dismiss_unit_vector(LayoutDirection::Rtl), (-1.0, 0.0));

    // Roundtrip from physical Side.
    for dir in [LayoutDirection::Ltr, LayoutDirection::Rtl] {
        for edge in SheetEdge::ALL {
            assert_eq!(SheetEdge::from_side(edge.resolve(dir), dir), edge);
        }
    }
}

#[test]
fn sheet_detent_resolves_fit_content_px_and_fractions() {
    assert!((SheetDetent::Peek.resolve_px(800.0, None) - 200.0).abs() < 1e-3);
    assert!((SheetDetent::Half.resolve_px(800.0, None) - 400.0).abs() < 1e-3);
    assert!((SheetDetent::Full.resolve_px(800.0, None) - 736.0).abs() < 1e-3);
    assert!((SheetDetent::Px(320.0).resolve_px(800.0, None) - 320.0).abs() < 1e-3);
    assert!((SheetDetent::Fraction(0.6).resolve_px(1000.0, None) - 600.0).abs() < 1e-3);
    assert!((SheetDetent::FitContent.resolve_px(800.0, Some(280.0)) - 280.0).abs() < 1e-3);
    // FitContent clamps to max 92% of viewport.
    assert!((SheetDetent::FitContent.resolve_px(800.0, Some(9999.0)) - 736.0).abs() < 1e-3);
}

#[test]
fn bottom_sheet_drag_rubber_band_scroll_handoff_and_velocity_dismiss() {
    let mut st = SheetState::new(
        SheetEdge::Bottom,
        &[SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
        1,
        800.0,
    )
    .with_open_immediate(true);

    assert_eq!(st.progress(), 1.0);
    assert!((st.extent_px() - 400.0).abs() < 1e-2);

    // 1. Scroll handoff: dragging down while inner scroll_top = 120px hands off to inner scroll.
    st.begin_drag(false);
    let h = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 80.0, 120.0);
    assert!(matches!(h, DragHandoff::InnerScroll { .. }));
    assert!((st.extent_px() - 400.0).abs() < 1e-2);

    // Dragging past scroll_top = 120px (e.g. total_dy = 220px) moves sheet by 100px.
    let h2 = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 220.0, 120.0);
    assert!(matches!(h2, DragHandoff::SheetMoved { .. }));
    assert!((st.extent_px() - 300.0).abs() < 1e-2);

    // 2. Rubber-banding past Full detent (736px).
    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, -500.0, 0.0);
    assert!((st.extent_px() - 736.0).abs() < 1e-2);
    // Negative slide offset provides rubber-band pull feedback while bounded well below raw overscroll.
    let overscroll = st.slide_offset_px();
    assert!(overscroll < 0.0 && overscroll > -120.0, "overscroll={overscroll}");

    // Releasing springs overscroll back to 0 cleanly.
    let outcome = st.end_drag_2d(LayoutDirection::Ltr, 0.0, 0.0, true);
    assert!(matches!(outcome, SheetSnapOutcome::Snapped { detent: SheetDetent::Full, .. }));
    for _ in 0..120 {
        if !st.step(1.0 / 60.0) {
            break;
        }
    }
    assert!(st.slide_offset_px().abs() < 0.5);

    // 3. Dragging below Peek detent scrubs progress 1.0 -> 0.0 and dismisses on release.
    st.snap_to(0, false);
    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 120.0, 0.0); // 120 / 200 = 0.6 dismissed -> progress = 0.4
    assert!((st.progress() - 0.4).abs() < 1e-2, "progress={}", st.progress());
    let out = st.end_drag_2d(LayoutDirection::Ltr, 0.0, 200.0, true);
    assert_eq!(out, SheetSnapOutcome::Dismissed);
    assert!(!st.is_open());
    assert_eq!(st.lifecycle(), SheetLifecycleState::Closing);
    for _ in 0..120 {
        if !st.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(st.lifecycle(), SheetLifecycleState::Closed);
    assert_eq!(st.progress(), 0.0);
}

#[test]
fn side_sheet_axis_lock_yields_to_vertical_scroll_and_respects_rtl() {
    let mut st = SheetState::new(SheetEdge::Leading, &[SheetDetent::Px(320.0)], 0, 1200.0)
        .with_open_immediate(true);

    // Vertical body gesture inside a horizontal sheet must NOT start dismissing!
    st.begin_drag(false);
    let vert = st.update_drag_2d(LayoutDirection::Ltr, 2.0, 40.0, 0.0);
    assert!(matches!(vert, DragHandoff::InnerScroll { .. }));
    assert_eq!(st.progress(), 1.0);

    // In LTR, Leading is Left -> dragging LEFT (-dx) dismisses.
    st.begin_drag(false);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, -160.0, 4.0, 0.0);
    assert!((st.progress() - 0.5).abs() < 1e-2, "LTR leading progress={}", st.progress());
    let (tx, ty) = st.translate_xy(LayoutDirection::Ltr);
    assert!(tx < -100.0 && ty.abs() < 1e-3, "LTR leading translate=({tx}, {ty})");

    // In RTL, Leading is Right -> dragging RIGHT (+dx) dismisses!
    st.open_at(0, false);
    st.begin_drag(false);
    let _ = st.update_drag_2d(LayoutDirection::Rtl, 160.0, 2.0, 0.0);
    assert!((st.progress() - 0.5).abs() < 1e-2, "RTL leading progress={}", st.progress());
    let (tx_rtl, ty_rtl) = st.translate_xy(LayoutDirection::Rtl);
    assert!(tx_rtl > 100.0 && ty_rtl.abs() < 1e-3, "RTL leading translate=({tx_rtl}, {ty_rtl})");
}

#[test]
fn top_sheet_drags_upward_to_dismiss() {
    let mut st = SheetState::new(SheetEdge::Top, &[SheetDetent::Px(260.0)], 0, 900.0)
        .with_open_immediate(true);
    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, -130.0, 0.0);
    assert!((st.progress() - 0.5).abs() < 1e-2);
    let (tx, ty) = st.translate_xy(LayoutDirection::Ltr);
    assert!(tx.abs() < 1e-3 && ty < -100.0, "Top translate=({tx}, {ty})");
    let out = st.end_drag_2d(LayoutDirection::Ltr, 0.0, -900.0, false);
    assert_eq!(out, SheetSnapOutcome::Dismissed);
    assert_eq!(st.lifecycle(), SheetLifecycleState::Closed);
}

#[test]
fn reduced_motion_cross_fades_without_slide_or_presenter_scale() {
    let mut st = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Half], 0, 800.0)
        .with_reduced_motion(true);
    st.open_at(0, true);
    assert_eq!(st.slide_offset_px(), 0.0);
    assert!(st.step(0.06));
    assert!(st.opacity() > 0.2 && st.opacity() < 0.8);
    assert_eq!(st.slide_offset_px(), 0.0, "reduced motion must never slide");
    assert!(!st.step(0.10));
    assert_eq!(st.opacity(), 1.0);

    // Presenter under reduced motion preserves dim alpha but suppresses scale/corners/blur.
    let mut presenter = SheetPresenterState::new(PresenterEffectConfig::blurred(10.0));
    let _tok = presenter.register(Side::Bottom, 1.0, None);
    let tf = presenter.evaluate(true);
    assert!(tf.active);
    assert_eq!(tf.scale, 1.0);
    assert_eq!(tf.translate_x, 0.0);
    assert_eq!(tf.translate_y, 0.0);
    assert_eq!(tf.corner_radius_px, 0.0);
    assert_eq!(tf.blur_px, 0.0);
    assert!(tf.dim_alpha > 0.3);
}

#[test]
fn presenter_scrubs_single_and_stacked_sheets_and_decays_cleanly() {
    let mut presenter = SheetPresenterState::new(PresenterEffectConfig::blurred(8.0));
    assert_eq!(presenter.evaluate(false), PresenterTransform::IDLE);

    let t1 = presenter.register(Side::Bottom, 0.5, None);
    let mid = presenter.evaluate(false);
    assert!(mid.active);
    assert!((mid.scale - 0.97).abs() < 1e-3, "mid scale={}", mid.scale);
    assert!((mid.corner_radius_px - 8.0).abs() < 1e-3);
    assert!((mid.blur_px - 4.0).abs() < 1e-3);
    assert!(mid.translate_y < 0.0, "bottom sheet pushes screen upward");

    presenter.update(t1, Side::Bottom, 1.0, None);
    let full = presenter.evaluate(false);
    assert!((full.scale - 0.94).abs() < 1e-3);
    assert!((full.corner_radius_px - 16.0).abs() < 1e-3);
    assert!((full.blur_px - 8.0).abs() < 1e-3);

    // Stacked second sheet compounds scale smoothly.
    let t2 = presenter.register(Side::Right, 1.0, None);
    let stacked = presenter.evaluate(false);
    assert_eq!(stacked.active_count, 2);
    assert!((stacked.scale - 0.91).abs() < 1e-3, "stacked scale={}", stacked.scale);
    assert!(stacked.translate_x < 0.0, "top right sheet pushes screen left");

    // Closing top sheet with animated decay returns smoothly to single-sheet scale.
    presenter.unregister(t2, true);
    assert!(presenter.has_decaying());
    for _ in 0..120 {
        if !presenter.step_decay(1.0 / 60.0) {
            break;
        }
    }
    assert!(!presenter.has_decaying());
    let after = presenter.evaluate(false);
    assert_eq!(after.active_count, 1);
    assert!((after.scale - 0.94).abs() < 1e-3);

    presenter.unregister(t1, false);
    assert_eq!(presenter.evaluate(false), PresenterTransform::IDLE);
}

#[test]
fn drag_release_spring_velocity_moves_in_release_direction_and_settles_at_target() {
    // 1. Upward release from Half detent with non-zero velocity continues upward first and
    //    settles at the snapped detent (never using velocity as the spring target).
    let mut st = SheetState::new(
        SheetEdge::Bottom,
        &[SheetDetent::Peek, SheetDetent::Half, SheetDetent::Full],
        1,
        800.0,
    )
    .with_open_immediate(true);

    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 20.0, 0.0); // extent = 380px
    assert!((st.extent_px() - 380.0).abs() < 1e-2);
    // Release with a gentle downward velocity (vy = +250 px/s -> extent_vel = -250 px/s):
    // projected extent = 380 - 250 * 0.14 = 345px -> still nearest Half (400px), so the
    // spring target is 400px while initial velocity is downward (-250 px/s).
    let outcome = st.end_drag_2d(LayoutDirection::Ltr, 0.0, 250.0, true);
    assert!(matches!(outcome, SheetSnapOutcome::Snapped { detent: SheetDetent::Half, .. }));
    let _ = st.step(1.0 / 120.0);
    assert!(
        st.extent_px() < 380.0,
        "initial step must follow downward release velocity before rebounding, got {}",
        st.extent_px()
    );
    for _ in 0..180 {
        if !st.step(1.0 / 60.0) {
            break;
        }
    }
    assert!(
        (st.extent_px() - 400.0).abs() < 0.5,
        "extent must settle at Half detent (400px), got {}",
        st.extent_px()
    );

    // 2. Animated open_at(index, true) springs progress 0 -> 1 and reaches Open lifecycle.
    let mut opening = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Half], 0, 800.0);
    opening.open_at(0, true);
    assert_eq!(opening.lifecycle(), SheetLifecycleState::Opening);
    let _ = opening.step(1.0 / 60.0);
    assert!(
        opening.progress() > 0.01,
        "animated open must advance progress toward 1.0, got {}",
        opening.progress()
    );
    for _ in 0..180 {
        if !opening.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(opening.lifecycle(), SheetLifecycleState::Open);
    assert!((opening.progress() - 1.0).abs() < 1e-3);

    // 3. Animated close with downward release velocity closes faster than zero-velocity close.
    let mut fast_close = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Half], 0, 800.0)
        .with_open_immediate(true);
    let mut zero_close = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Half], 0, 800.0)
        .with_open_immediate(true);
    fast_close.close(true, 1200.0);
    zero_close.close(true, 0.0);
    let _ = fast_close.step(1.0 / 60.0);
    let _ = zero_close.step(1.0 / 60.0);
    assert!(
        fast_close.progress() < zero_close.progress(),
        "fast downward flick close ({}) must progress faster than zero-velocity close ({})",
        fast_close.progress(),
        zero_close.progress()
    );
    for _ in 0..180 {
        if !fast_close.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(fast_close.lifecycle(), SheetLifecycleState::Closed);
    assert_eq!(fast_close.progress(), 0.0);
}

#[test]
fn dockable_sheet_drag_morph_crossfade_reopen_and_discard() {
    let mut st = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Full], 0, 800.0)
        .with_dockable(true)
        .with_open_immediate(true);

    let open_rect = SheetDockRect::for_open_edge(Side::Bottom, 390.0, 800.0, st.extent_px(), 20.0);
    let dock_rect = SheetDockRect::new(16.0, 728.0, 358.0, 52.0, 26.0);

    // 1. Freshly opened from edge -> transition_kind is Edge (no dock morph yet).
    assert_eq!(st.transition_kind(), SheetCloseKind::Edge);
    assert!(st.morph_frame(LayoutDirection::Ltr, open_rect, dock_rect).is_none());

    // 2. Dragging downward past min detent immediately switches to Dock morph and scrubs geometry.
    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 368.0, 0.0); // 50% of 736px -> progress = 0.5
    assert_eq!(st.transition_kind(), SheetCloseKind::Dock);
    assert!((st.progress() - 0.5).abs() < 1e-2, "progress={}", st.progress());
    let mid = st
        .morph_frame(LayoutDirection::Ltr, open_rect, dock_rect)
        .expect("morph frame active during dock drag");
    assert!(mid.morphing);
    assert!(mid.hide_dock_source);
    assert!((mid.x - 8.0).abs() < 1.0, "mid.x={}", mid.x);
    assert!((mid.width - 374.0).abs() < 1.0, "mid.width={}", mid.width);
    // Top corners interpolate 26 -> 20 (= 23), bottom corners interpolate 26 -> 0 (= 13).
    assert!((mid.corner_radii[0] - 23.0).abs() < 0.5);
    assert!((mid.corner_radii[2] - 13.0).abs() < 0.5);
    assert!(mid.content_opacity > 0.1 && mid.content_opacity < 0.9);
    assert!(mid.dock_preview_opacity > 0.0 && mid.dock_preview_opacity < 0.9);

    // 3. Flicking down docks (instead of Dismissed) and settles cleanly at dock_rect.
    let out = st.end_drag_2d(LayoutDirection::Ltr, 0.0, 800.0, true);
    assert_eq!(out, SheetSnapOutcome::Docked);
    assert_eq!(st.lifecycle(), SheetLifecycleState::Closing);
    for _ in 0..180 {
        if !st.step(1.0 / 60.0) {
            break;
        }
    }
    assert!(st.is_docked());
    assert!(!st.is_mounted());
    let settled_dock = st
        .morph_frame(LayoutDirection::Ltr, open_rect, dock_rect)
        .expect("settled dock morph frame");
    assert!(!settled_dock.hide_dock_source);
    assert!((settled_dock.x - dock_rect.x).abs() < 1e-2);
    assert!((settled_dock.y - dock_rect.y).abs() < 1e-2);
    assert!((settled_dock.width - dock_rect.width).abs() < 1e-2);
    assert!((settled_dock.height - dock_rect.height).abs() < 1e-2);
    assert_eq!(settled_dock.content_opacity, 0.0);
    assert_eq!(settled_dock.dock_preview_opacity, 1.0);

    // 4. Reopening from docked state automatically uses SheetCloseKind::Dock and springs to open_rect.
    st.open_at(0, true);
    assert_eq!(st.transition_kind(), SheetCloseKind::Dock);
    assert!(!st.is_docked());
    assert_eq!(st.lifecycle(), SheetLifecycleState::Opening);
    for _ in 0..180 {
        if !st.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(st.lifecycle(), SheetLifecycleState::Open);
    let settled_open = st
        .morph_frame(LayoutDirection::Ltr, open_rect, dock_rect)
        .expect("settled open morph frame");
    assert!(!settled_open.morphing);
    assert!(settled_open.hide_dock_source);
    assert_eq!(settled_open.content_opacity, 1.0);
    assert_eq!(settled_open.dock_preview_opacity, 0.0);
    assert!((settled_open.corner_radii[0] - 20.0).abs() < 1e-2);
    assert!(settled_open.corner_radii[2].abs() < 1e-2);

    // 5. Explicit discard (`close`) switches back to Edge transition and clears docked flag.
    st.close(false, 0.0);
    assert_eq!(st.transition_kind(), SheetCloseKind::Edge);
    assert!(!st.is_docked());
    assert!(st.morph_frame(LayoutDirection::Ltr, open_rect, dock_rect).is_none());
}

#[test]
fn dock_morph_respects_reduced_motion_and_all_edges_and_invalid_rect() {
    // Reduced motion keeps geometry fixed at open_rect and fades opacity cleanly.
    let mut rm = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Half], 0, 800.0)
        .with_dockable(true)
        .with_reduced_motion(true);
    rm.open_from_dock(0, true);
    let _ = rm.step(0.06);
    let open = SheetDockRect::for_open_edge(Side::Bottom, 400.0, 800.0, 400.0, 16.0);
    let dock = SheetDockRect::new(20.0, 730.0, 360.0, 48.0, 24.0);
    let f = rm.morph_frame(LayoutDirection::Ltr, open, dock).unwrap();
    assert!(!f.morphing);
    assert_eq!(f.x, open.x);
    assert_eq!(f.y, open.y);
    assert_eq!(f.width, open.width);
    assert_eq!(f.height, open.height);
    assert!(f.panel_opacity > 0.2 && f.panel_opacity < 0.8);
    assert_eq!(f.dock_preview_opacity, 0.0);

    // Invalid (zero-sized) dock rect safely returns None (falls back to standard edge slide).
    assert!(rm
        .morph_frame(LayoutDirection::Ltr, open, SheetDockRect::new(0.0, 0.0, 0.0, 0.0, 0.0))
        .is_none());

    // Side edges (Leading in RTL = Right) round only left inner corners when open.
    let mut side_st = SheetState::new(SheetEdge::Leading, &[SheetDetent::Px(320.0)], 0, 1200.0)
        .with_dockable(true);
    side_st.open_from_dock(0, false);
    let open_r = SheetDockRect::for_open_edge(Side::Right, 1200.0, 800.0, 320.0, 16.0);
    let dock_r = SheetDockRect::new(1120.0, 360.0, 64.0, 80.0, 20.0);
    let fr = side_st.morph_frame(LayoutDirection::Rtl, open_r, dock_r).unwrap();
    assert_eq!(fr.corner_radii, [16.0, 0.0, 0.0, 16.0]);

    // Bottom-flush docked sheet lip keeps bottom corners 0.0 throughout the entire morph.
    let mut lip_st = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Full], 0, 800.0)
        .with_dockable(true);
    lip_st.open_from_dock(0, true);
    let _ = lip_st.step(0.08);
    let open_b = SheetDockRect::for_open_edge(Side::Bottom, 400.0, 800.0, 800.0, 20.0);
    let flush_dock = SheetDockRect::new(0.0, 720.0, 400.0, 80.0, 24.0);
    let mid_lip = lip_st.morph_frame(LayoutDirection::Ltr, open_b, flush_dock).unwrap();
    assert!(mid_lip.morphing);
    assert!(mid_lip.corner_radii[0] >= 20.0 && mid_lip.corner_radii[0] <= 24.0);
    assert_eq!(mid_lip.corner_radii[2], 0.0);
    assert_eq!(mid_lip.corner_radii[3], 0.0);
}

#[test]
fn dock_drag_up_tracks_1_to_1_commits_or_rebounds_and_catches_mid_flight() {
    let mut st = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Full], 0, 800.0)
        .with_dockable(true);
    let open_rect = SheetDockRect::for_open_edge(Side::Bottom, 390.0, 800.0, st.detent_px(0), 20.0);
    let dock_rect = SheetDockRect::new(0.0, 744.0, 390.0, 56.0, 22.0);
    st.set_dock_extent_px(dock_rect.height);
    // Travel = 736 - 56 = 680 px.

    // 1. Drag UP 170px from dock -> progress = 170 / 680 = 0.25, top edge moves exactly 170px up!
    st.begin_drag_from_dock(0);
    assert!(st.is_dragging());
    assert!(st.is_mounted());
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, -170.0, 0.0);
    assert!((st.progress() - 0.25).abs() < 1e-2, "progress={}", st.progress());
    let f = st.morph_frame(LayoutDirection::Ltr, open_rect, dock_rect).unwrap();
    assert!((f.y - (dock_rect.y - 170.0)).abs() < 1.0, "expected 1:1 y={}, got {}", dock_rect.y - 170.0, f.y);

    // 2. Pulling back below threshold (68px = 0.10) and releasing with zero velocity springs back to dock.
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, -68.0, 0.0);
    assert!((st.progress() - 0.10).abs() < 1e-2);
    let rebound = st.end_drag_2d(LayoutDirection::Ltr, 0.0, 0.0, true);
    assert_eq!(rebound, SheetSnapOutcome::Docked);
    assert_eq!(st.lifecycle(), SheetLifecycleState::Closing);
    for _ in 0..180 {
        if !st.step(1.0 / 60.0) {
            break;
        }
    }
    assert!(st.is_docked());
    assert!(!st.is_mounted());

    // 3. Fast upward flick from just 40px commits open with upward velocity handoff.
    st.begin_drag_from_dock(0);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, -40.0, 0.0);
    let snap = st.end_drag_2d(LayoutDirection::Ltr, 0.0, -900.0, true);
    assert!(matches!(snap, SheetSnapOutcome::Snapped { index: 0, .. }));
    assert_eq!(st.lifecycle(), SheetLifecycleState::Opening);
    let p0 = st.progress();
    let _ = st.step(1.0 / 60.0);
    assert!(st.progress() > p0 + 0.04, "upward flick must accelerate open immediately");
    for _ in 0..180 {
        if !st.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(st.lifecycle(), SheetLifecycleState::Open);
    assert!((st.progress() - 1.0).abs() < 1e-3);

    // 4. Mid-flight catch while docking: start animated dock, step halfway, catch with begin_drag,
    //    pull back up without any discontinuity, and snap open cleanly.
    st.dock(true, 400.0);
    assert_eq!(st.lifecycle(), SheetLifecycleState::Closing);
    for _ in 0..8 {
        let _ = st.step(1.0 / 60.0);
    }
    let caught_p = st.progress();
    assert!(caught_p > 0.1 && caught_p < 0.9, "expected mid-flight progress, got {caught_p}");
    st.begin_drag(true);
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, 0.0, 0.0);
    assert!((st.progress() - caught_p).abs() < 1e-3, "mid-flight catch must not jump");
    let _ = st.update_drag_2d(LayoutDirection::Ltr, 0.0, -200.0, 0.0);
    assert!(st.progress() > caught_p + 0.2, "pulling caught sheet upward must increase progress");
    let reversed = st.end_drag_2d(LayoutDirection::Ltr, 0.0, -500.0, true);
    assert!(matches!(reversed, SheetSnapOutcome::Snapped { .. }));
    for _ in 0..180 {
        if !st.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(st.lifecycle(), SheetLifecycleState::Open);
    assert!(st.is_open());

    // 5. RTL side sheet drag-inward from dock: Leading in RTL is Right, so dragging LEFT (-dx) opens.
    let mut rtl = SheetState::new(SheetEdge::Leading, &[SheetDetent::Px(320.0)], 0, 1200.0)
        .with_dockable(true);
    rtl.set_dock_extent_px(48.0);
    rtl.begin_drag_from_dock(0);
    let _ = rtl.update_drag_2d(LayoutDirection::Rtl, -136.0, 0.0, 0.0); // 136 / (320 - 48) = 0.5
    assert!((rtl.progress() - 0.5).abs() < 1e-2, "RTL dock drag progress={}", rtl.progress());
    let rtl_out = rtl.end_drag_2d(LayoutDirection::Rtl, -100.0, 0.0, false);
    assert!(matches!(rtl_out, SheetSnapOutcome::Snapped { .. }));
    assert_eq!(rtl.lifecycle(), SheetLifecycleState::Open);
}

#[test]
fn mid_flight_begin_drag_does_not_teleport_and_tap_on_closing_body_resumes_close() {
    // 1. Holding handle mid-Opening immediately enters Dragging and pauses step(16ms) with zero teleport.
    let mut opening = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Full], 0, 800.0)
        .with_dockable(true);
    opening.open_from_dock(0, true);
    for _ in 0..5 {
        let _ = opening.step(1.0 / 60.0);
    }
    let p_mid = opening.progress();
    assert!(p_mid > 0.05 && p_mid < 0.9, "p_mid={p_mid}");
    opening.begin_drag(true);
    assert!(opening.is_dragging());
    assert_eq!(opening.lifecycle(), SheetLifecycleState::Dragging);
    let _ = opening.step(1.0 / 60.0);
    assert!(
        (opening.progress() - p_mid).abs() < 1e-4,
        "handle hold must not teleport progress: expected {p_mid}, got {}",
        opening.progress()
    );

    // 2. Tapping a Closing sheet body pauses while pointer is down, does NOT flip open=true,
    //    and cancel_pending_drag() resumes closing cleanly to Closed/docked (never wedges open).
    let mut closing = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Full], 0, 800.0)
        .with_dockable(true)
        .with_open_immediate(true);
    closing.dock(true, 300.0);
    for _ in 0..6 {
        let _ = closing.step(1.0 / 60.0);
    }
    let p_close = closing.progress();
    assert!(p_close > 0.1 && p_close < 0.9, "p_close={p_close}");
    closing.begin_drag(false);
    assert!(!closing.is_dragging());
    assert!(!closing.is_open(), "body pointer-down must not flip open=true before slop");
    assert_eq!(
        closing.transition_kind(),
        SheetCloseKind::Dock,
        "body pointer-down must preserve dock transition before slop"
    );
    let _ = closing.step(1.0 / 60.0);
    assert!(
        (closing.progress() - p_close).abs() < 1e-4,
        "body hold must pause closing spring without teleporting: expected {p_close}, got {}",
        closing.progress()
    );
    assert!(closing.cancel_pending_drag(), "cancelling pending drag must resume closing spring");
    assert_eq!(closing.lifecycle(), SheetLifecycleState::Closing);
    for _ in 0..180 {
        if !closing.step(1.0 / 60.0) {
            break;
        }
    }
    assert_eq!(closing.lifecycle(), SheetLifecycleState::Closed);
    assert!(!closing.is_open());
    assert!(closing.is_docked());

    // 3. Mid-drag reversal: drag UP from dock past 0.25, then push back DOWN with downward
    //    velocity below flick threshold -> must dock instead of snapping open against velocity.
    let mut rev = SheetState::new(SheetEdge::Bottom, &[SheetDetent::Full], 0, 800.0)
        .with_dockable(true);
    rev.set_dock_extent_px(56.0);
    rev.begin_drag_from_dock(0);
    let _ = rev.update_drag_2d(LayoutDirection::Ltr, 0.0, -238.0, 0.0); // 238 / 680 = 0.35
    assert!((rev.progress() - 0.35).abs() < 1e-2);
    // Downward velocity +450 px/s (< 600 flick threshold): projected_progress = 0.35 - 0.106 = 0.244 < 0.25.
    let out = rev.end_drag_2d(LayoutDirection::Ltr, 0.0, 450.0, true);
    assert_eq!(out, SheetSnapOutcome::Docked, "downward reversal must dock, not snap open");
    assert!(!rev.is_open());
    assert_eq!(rev.lifecycle(), SheetLifecycleState::Closing);
    for _ in 0..180 {
        if !rev.step(1.0 / 60.0) {
            break;
        }
    }
    assert!(rev.is_docked());
}


