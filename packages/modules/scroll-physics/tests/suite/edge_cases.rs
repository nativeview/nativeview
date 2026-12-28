//! Edge-case tests for `nativeview-scroll-physics` and core [`ScrollPhysicsEngine`] contracts:
//!
//! - Non-finite (`NaN`/`Inf`) deltas, snap targets, `SnapQuery`, and `dt_s` sanitization
//! - Underdamped `SpringSpec::bouncy()` impact bounce zero-crossing settle
//! - Zero-max / zero-viewport containers, empty `DetentSnap`, invalid `ScrollPhysics` overrides
//! - Rapid discrete wheel reversals

use nativeview_engine::Viewport;
use nativeview_layout::{
    InstantScrollPhysics, LaidOutScene, ScrollAxis, ScrollContainerCtx, ScrollDeltaResult,
    ScrollInputKind, ScrollPhysicsEngine, ScrollTouchPhase, TaffyStoreLayout,
};
use nativeview_physics::{DecaySpec, RubberBandSpec, SmoothWheelSpec, SpringSpec};
use nativeview_scroll_physics::{
    ComposedScrollBehavior, DetentSnap, FixedExtentSnap, PageSnap, PlatformScrollPhysics,
    PooledScrollPhysics, ScrollBehavior, ScrollPhysics, ScrollSnapMode, SnapPhysics, SnapQuery,
    SpringReturn,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
};

fn settle(scene: &mut LaidOutScene<TaffyStoreLayout>, store: &NodeStore) {
    for _ in 0..600 {
        let (active, _) = scene.step_scroll_physics(store, 1.0 / 120.0);
        if !active {
            break;
        }
    }
    assert!(
        !scene.has_active_scroll_physics(),
        "scroll physics failed to settle within 600 steps"
    );
}

#[test]
fn non_finite_deltas_snap_targets_and_queries_are_sanitized() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let sc = {
        let mut tx = store.tx();
        let sc = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Both).bounce(true);
        tx.edit::<Layout>(child)
            .width(Length::points(800.0))
            .height(Length::points(800.0))
            .flex_shrink(0.0);
        tx.set_children(sc, &[child]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };

    // 1. Direct-trait non-finite deltas on InstantScrollPhysics & PooledScrollPhysics.
    let ctx = ScrollContainerCtx {
        store: &store,
        node: sc,
        viewport: (200.0, 200.0),
        offset: (50.0, 50.0),
        max_offset: (600.0, 600.0),
        allow_axes: (true, true),
        overscroll_behavior: (OverscrollBehavior::Auto, OverscrollBehavior::Auto),
        bounce_requested: true,
    };
    let mut instant = InstantScrollPhysics;
    let mut pooled = PlatformScrollPhysics::apple();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut res = ScrollDeltaResult {
            next_offset: ctx.offset,
            remaining: (bad, bad),
            ..Default::default()
        };
        instant.on_scroll_delta(&ctx, bad, bad, ScrollInputKind::Instant, &mut res);
        assert_eq!(res.next_offset, (50.0, 50.0));
        assert_eq!(res.remaining, (0.0, 0.0));
        assert!(!res.consumed_x && !res.consumed_y);

        let mut res_p = ScrollDeltaResult {
            next_offset: ctx.offset,
            remaining: (bad, bad),
            ..Default::default()
        };
        pooled.on_scroll_delta(&ctx, bad, bad, ScrollInputKind::DiscreteLines, &mut res_p);
        assert_eq!(res_p.next_offset, (50.0, 50.0));
        assert_eq!(res_p.remaining, (0.0, 0.0));
        assert!(!pooled.has_active());

        assert!(!pooled.on_outermost_overscroll(
            &ctx,
            ScrollAxis::Y,
            bad,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: 16,
            },
        ));
    }

    // 2. SnapQuery with non-finite projected_position / position across all built-in Snaps.
    let detents = DetentSnap::new(&[0.0, 150.0, 400.0]);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let q_fallback = SnapQuery {
            position: 160.0,
            velocity: 0.0,
            projected_position: bad,
            viewport: 200.0,
            max_offset: 600.0,
        };
        assert_eq!(PageSnap.snap_target(q_fallback), Some(200.0));
        assert_eq!(
            FixedExtentSnap::new(100.0, 0.0).snap_target(q_fallback),
            Some(200.0)
        );
        assert_eq!(detents.snap_target(q_fallback), Some(150.0));

        let q_both_bad = SnapQuery {
            position: bad,
            velocity: 0.0,
            projected_position: bad,
            viewport: 200.0,
            max_offset: 600.0,
        };
        assert_eq!(PageSnap.snap_target(q_both_bad), None);
        assert_eq!(
            FixedExtentSnap::new(100.0, 0.0).snap_target(q_both_bad),
            None
        );
        assert_eq!(detents.snap_target(q_both_bad), None);
    }

    // 3. Custom ScrollBehavior returning NaN / Inf snap target is ignored cleanly.
    struct BadSnapBehavior(f32);
    impl ScrollBehavior for BadSnapBehavior {
        fn bounce_by_default(&self) -> bool {
            false
        }
        fn rubber_band_spec(&self) -> Option<RubberBandSpec> {
            None
        }
        fn decay_spec(&self) -> Option<DecaySpec> {
            None
        }
        fn snap_target(&self, _query: SnapQuery) -> Option<f32> {
            Some(self.0)
        }
        fn return_spring(&self) -> SpringSpec {
            SpringReturn::apple().0
        }
        fn smooth_wheel_spec(&self) -> Option<SmoothWheelSpec> {
            None
        }
    }
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport {
            width: 200.0,
            height: 200.0,
            scale_factor: 1.0,
        });
        scene.set_scroll_physics(Box::new(PooledScrollPhysics::new(BadSnapBehavior(bad))));
        scene.commit_frame(&store, &changes);

        let _ = scene.apply_scroll_chain(
            &store,
            sc,
            0.0,
            75.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 10,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            sc,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 200,
            },
        );
        assert!(!scene.has_active_scroll_physics());
        assert!(scene.scroll_offset(sc).1.is_finite());
        assert!((scene.scroll_offset(sc).1 - 75.0).abs() < 1e-3);
    }
}

#[test]
fn underdamped_spring_boundary_impact_settles_without_opposite_sign_overscroll() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let sc = {
        let mut tx = store.tx();
        let sc = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(200.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(200.0))
            .height(Length::points(300.0));
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical).bounce(true);
        tx.edit::<Layout>(child)
            .width(Length::points(200.0))
            .height(Length::points(1200.0))
            .flex_shrink(0.0);
        tx.set_children(sc, &[child]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 200.0,
        height: 300.0,
        scale_factor: 1.0,
    });
    let bouncy = ComposedScrollBehavior::new().with_spring(SpringReturn(
        SpringSpec::bouncy().with_rest_thresholds(0.25, 5.0),
    ));
    scene.set_scroll_physics(Box::new(bouncy.into_engine()));
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);

    // Top-boundary momentum impact: overscroll dips negative and never crosses positive.
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 40.0);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -28.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 18,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 20,
        },
    );
    let mut saw_neg = false;
    for _ in 0..400 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
        let ov = scene.scroll_overscroll(sc).1;
        if ov < -1.0 {
            saw_neg = true;
        }
        assert!(
            ov <= 1e-4,
            "top-edge bouncy impact crossed into positive overscroll: {ov}"
        );
        if !active {
            break;
        }
    }
    assert!(saw_neg, "expected negative impact bounce at top edge");
    assert!(!scene.has_active_scroll_physics());
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);

    // Bottom-boundary momentum impact: overscroll goes positive and never crosses negative.
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 860.0);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 200,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        28.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 208,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 210,
        },
    );
    let mut saw_pos = false;
    for _ in 0..400 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
        let ov = scene.scroll_overscroll(sc).1;
        if ov > 1.0 {
            saw_pos = true;
        }
        assert!(
            ov >= -1e-4,
            "bottom-edge bouncy impact crossed into negative overscroll: {ov}"
        );
        if !active {
            break;
        }
    }
    assert!(saw_pos, "expected positive impact bounce at bottom edge");
    assert!(!scene.has_active_scroll_physics());
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);
}

#[test]
fn non_positive_dt_zero_bounds_empty_detents_invalid_table_and_wheel_reversals() {
    // 1. Empty / invalid DetentSnap.
    let empty = DetentSnap::default();
    assert!(empty.is_empty());
    let filtered = DetentSnap::new(&[f32::NAN, f32::INFINITY, -10.0]);
    assert!(filtered.is_empty());
    let q = SnapQuery {
        position: 50.0,
        velocity: 0.0,
        projected_position: 50.0,
        viewport: 200.0,
        max_offset: 400.0,
    };
    assert_eq!(empty.snap_target(q), None);
    assert_eq!(filtered.snap_target(q), None);

    // 2. Zero max / zero viewport container + invalid ScrollPhysics table values + bad dt_s.
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (zero_sc, bad_ov_sc) = {
        let mut tx = store.tx();
        let zero_sc = tx.create();
        let zero_child = tx.create();
        let bad_ov_sc = tx.create();
        let tall_child = tx.create();

        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(zero_sc)
            .width(Length::points(0.0))
            .height(Length::points(0.0));
        tx.edit::<Scroll>(zero_sc)
            .axes(ScrollAxes::Both)
            .bounce(true);
        tx.edit::<Layout>(zero_child)
            .width(Length::points(0.0))
            .height(Length::points(0.0));

        tx.edit::<Layout>(bad_ov_sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(bad_ov_sc)
            .axes(ScrollAxes::Vertical)
            .bounce(true);
        tx.edit::<ScrollPhysics>(bad_ov_sc)
            .snap_mode(ScrollSnapMode::FixedExtent)
            .snap_extent(-25.0)
            .deceleration_per_ms(nativeview_scroll_physics::ScrollDecelerationPerMs(1.5))
            .spring_omega(-4.0);
        tx.edit::<Layout>(tall_child)
            .width(Length::points(300.0))
            .height(Length::points(1000.0))
            .flex_shrink(0.0);

        tx.set_children(zero_sc, &[zero_child]);
        tx.set_children(bad_ov_sc, &[tall_child]);
        tx.set_children(NodeId::ROOT, &[zero_sc, bad_ov_sc]);
        tx.commit_into(&mut changes);
        (zero_sc, bad_ov_sc)
    };

    assert_eq!(
        store
            .try_row::<ScrollPhysics>(bad_ov_sc)
            .unwrap()
            .wheel_smooth_tau(),
        -1.0
    );

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 300.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);

    let out_z = scene.apply_scroll_chain(
        &store,
        zero_sc,
        50.0,
        -50.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    assert!(!out_z.consumed_x && !out_z.consumed_y && !out_z.active_physics);
    assert_eq!(scene.scroll_overscroll(zero_sc), (0.0, 0.0));

    // Default `wheel_smooth_tau = -1.0` inherits SmoothWheel; rapid reversals converge cleanly.
    for step in 0..8 {
        let dy = if step % 2 == 0 { 60.0 } else { -20.0 };
        let _ = scene.apply_scroll_chain(&store, bad_ov_sc, 0.0, dy, ScrollInputKind::DiscreteLines);
        let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    }
    assert!(scene.has_active_scroll_physics());
    let y_before_bad_dt = scene.scroll_offset(bad_ov_sc).1;
    for bad_dt in [0.0, -0.016, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let (active, vis) = scene.step_scroll_physics(&store, bad_dt);
        assert!(active && !vis);
        assert_eq!(scene.scroll_offset(bad_ov_sc).1, y_before_bad_dt);
    }
    settle(&mut scene, &store);
    assert!(
        (scene.scroll_offset(bad_ov_sc).1 - 160.0).abs() < 0.5,
        "rapid wheel reversals drifted: got {}",
        scene.scroll_offset(bad_ov_sc).1
    );

    // Invalid NaN / 0 table values fall back to engine defaults and viewport extent (200px).
    {
        let mut tx = store.tx();
        tx.edit::<ScrollPhysics>(bad_ov_sc)
            .deceleration_per_ms(nativeview_scroll_physics::ScrollDecelerationPerMs(f32::NAN))
            .spring_omega(f32::NAN)
            .snap_extent(0.0);
        tx.commit_into(&mut changes);
    }
    let _ = scene.apply_scroll_chain(
        &store,
        bad_ov_sc,
        0.0,
        10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 500,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        bad_ov_sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 700,
        },
    );
    settle(&mut scene, &store);
    assert!(
        (scene.scroll_offset(bad_ov_sc).1 - 200.0).abs() < 0.5,
        "expected fallback to viewport snap 200.0, got {}",
        scene.scroll_offset(bad_ov_sc).1
    );
}
