//! Gesture lifecycle, diagonal 2D momentum, rubber-band catch/unwind non-teleportation,
//! programmatic seek cancellation, boundary momentum chaining, slow-drag release, and pool-cap
//! tests for [`PlatformScrollPhysics`] / [`PooledScrollPhysics`].

use nativeview_engine::Viewport;
use nativeview_layout::{
    LaidOutScene, ScrollContainerCtx, ScrollDeltaResult, ScrollInputKind, ScrollPhysicsEngine,
    ScrollTouchPhase, TaffyStoreLayout,
};
use nativeview_scroll_physics::{
    MAX_ACTIVE_SCROLL_ENTRIES, PlatformScrollPhysics, ScrollPhysicsProfile,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Layout, OverscrollBehavior, Scroll, ScrollAxes, register_core_tables,
};

fn make_single_scroller(
    axes: ScrollAxes,
    vp_w: f32,
    vp_h: f32,
    content_w: f32,
    content_h: f32,
    profile: ScrollPhysicsProfile,
) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let sc = {
        let mut tx = store.tx();
        let sc = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vp_w))
            .height(Length::points(vp_h));
        tx.edit::<Layout>(sc)
            .width(Length::points(vp_w))
            .height(Length::points(vp_h))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(axes).bounce(true);
        tx.edit::<Layout>(child)
            .width(Length::points(content_w))
            .height(Length::points(content_h))
            .flex_shrink(0.0);
        tx.set_children(sc, &[child]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: vp_w,
        height: vp_h,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::new(profile)));
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    (store, scene, sc)
}

#[test]
fn diagonal_2d_drag_preserves_both_x_and_y_fling_velocity() {
    let (store, mut scene, sc) = make_single_scroller(
        ScrollAxes::Both,
        200.0,
        200.0,
        2000.0,
        2000.0,
        ScrollPhysicsProfile::Apple,
    );
    scene.set_scroll_synthetic_momentum(true);

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        8.0,
        10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        28.0,
        36.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        28.0,
        36.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 42,
        },
    );
    let (before_x, before_y) = scene.scroll_offset(sc);
    let out = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 46,
        },
    );
    assert!(out.active_physics);
    for _ in 0..30 {
        let _ = scene.step_scroll_physics(&store, 1.0 / 60.0);
    }
    let (after_x, after_y) = scene.scroll_offset(sc);
    assert!(after_x > before_x + 150.0);
    assert!(after_y > before_y + 200.0);
}

#[test]
fn rubber_band_cancelled_on_touch_started_and_unwind_never_teleports() {
    let (store, mut scene, sc) = make_single_scroller(
        ScrollAxes::Vertical,
        200.0,
        300.0,
        200.0,
        1200.0,
        ScrollPhysicsProfile::Apple,
    );
    scene.set_scroll_synthetic_momentum(true);

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -120.0,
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
            timestamp_ms: 20,
        },
    );
    let _ = scene.step_scroll_physics(&store, 1.0 / 60.0);
    let caught_ov = scene.scroll_overscroll(sc).1;
    assert!(caught_ov < -5.0);

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 40,
        },
    );
    let _ = scene.step_scroll_physics(&store, 0.25);
    assert!((scene.scroll_overscroll(sc).1 - caught_ov).abs() < 1e-3);

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 50,
        },
    );
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    let before_unwind = scene.scroll_overscroll(sc).1;
    let _ = scene.apply_scroll_chain(&store, sc, 0.0, 40.0, ScrollInputKind::Instant);
    let after_unwind = scene.scroll_overscroll(sc).1;
    assert!(after_unwind > before_unwind + 5.0 && after_unwind < -1.0);
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    let after_step = scene.scroll_overscroll(sc).1;
    assert!(after_step >= after_unwind - 1e-3 && after_step <= 0.0);

    let _ = scene.apply_scroll_chain(&store, sc, 0.0, 500.0, ScrollInputKind::Instant);
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);
    let _ = scene.step_scroll_physics(&store, 1.0 / 60.0);
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);
}

#[test]
fn programmatic_set_scroll_offset_and_explicit_seek_cancel_physics_and_clear_overscroll() {
    let (mut store, mut scene, sc) = make_single_scroller(
        ScrollAxes::Vertical,
        200.0,
        300.0,
        200.0,
        1400.0,
        ScrollPhysicsProfile::Apple,
    );
    scene.set_scroll_synthetic_momentum(true);

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        40.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 30,
        },
    );
    assert!(scene.has_active_scroll_physics());
    let (_, cy, changed) = scene.set_scroll_offset_clamped(&store, sc, 0.0, 220.0);
    assert!(changed && (cy - 220.0).abs() < 1e-3);
    assert!(!scene.has_active_scroll_physics());
    let _ = scene.step_scroll_physics(&store, 0.1);
    assert!((scene.scroll_offset(sc).1 - 220.0).abs() < 1e-3);

    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 0.0);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -80.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 50,
        },
    );
    assert!(scene.scroll_overscroll(sc).1 < -5.0);
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc)
            .requested_scroll_y(Some(0.0))
            .requested_scroll_seq(1);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(scene.last_reconciled_scroll_nodes().contains(&sc));
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);
    assert!(!scene.has_active_scroll_physics());
}

#[test]
fn momentum_boundary_chaining_never_double_steps_ancestor_in_same_frame() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (outer, inner) = {
        let mut tx = store.tx();
        let outer = tx.create();
        let inner = tx.create();
        let leaf = tx.create();
        let tail = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(outer)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(outer)
            .axes(ScrollAxes::Vertical)
            .overscroll_behavior_y(OverscrollBehavior::Auto);
        tx.edit::<Layout>(inner)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(inner)
            .axes(ScrollAxes::Vertical)
            .overscroll_behavior_y(OverscrollBehavior::Auto);
        tx.edit::<Layout>(leaf)
            .width(Length::points(300.0))
            .height(Length::points(1200.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(tail)
            .width(Length::points(300.0))
            .height(Length::points(1200.0))
            .flex_shrink(0.0);
        tx.set_children(inner, &[leaf]);
        tx.set_children(outer, &[inner, tail]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (outer, inner)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 300.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 400.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 22.0);

    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -20.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 28,
        },
    );

    let _ = scene.step_scroll_physics(&store, 1.0 / 60.0);
    let outer_delta = 400.0 - scene.scroll_offset(outer).1;
    assert_eq!(scene.scroll_offset(inner).1, 0.0);
    assert!(outer_delta > 1.0 && outer_delta < 21.0);
}

#[test]
fn slow_drag_into_rubber_band_never_launches_outward_on_release() {
    let (store, mut scene, sc) = make_single_scroller(
        ScrollAxes::Vertical,
        200.0,
        300.0,
        200.0,
        1200.0,
        ScrollPhysicsProfile::Apple,
    );
    scene.set_scroll_synthetic_momentum(true);
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 80.0);

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -80.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 26,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        -4.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 42,
        },
    );
    let peak_at_release = scene.scroll_overscroll(sc).1.abs();
    assert!(peak_at_release > 0.5);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 44,
        },
    );
    for _ in 0..60 {
        let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
        let cur = scene.scroll_overscroll(sc).1.abs();
        assert!(cur <= peak_at_release + 1e-3);
    }
}

#[test]
fn physics_pool_bounds_entries_and_unphased_smooth_pixels_never_leak_dragging() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let count = MAX_ACTIVE_SCROLL_ENTRIES + 8;
    let scrollers = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(3000.0))
            .flex_direction(FlexDirection::Column);
        let mut list = Vec::with_capacity(count);
        for _ in 0..count {
            let sc = tx.create();
            let leaf = tx.create();
            tx.edit::<Layout>(sc)
                .width(Length::points(200.0))
                .height(Length::points(100.0))
                .flex_shrink(0.0)
                .flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical).bounce(true);
            tx.edit::<Layout>(leaf)
                .width(Length::points(200.0))
                .height(Length::points(500.0))
                .flex_shrink(0.0);
            tx.set_children(sc, &[leaf]);
            list.push(sc);
        }
        tx.set_children(NodeId::ROOT, &list);
        tx.commit_into(&mut changes);
        list
    };

    let mut engine = PlatformScrollPhysics::apple();
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 3000.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    scene.set_scroll_physics(Box::new(engine.clone()));

    let out = scene.apply_scroll_chain(
        &store,
        scrollers[0],
        0.0,
        40.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::None,
            timestamp_ms: 10,
        },
    );
    assert!(!out.active_physics);

    let _ = scene.apply_scroll_chain(
        &store,
        scrollers[1],
        0.0,
        -60.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::None,
            timestamp_ms: 20,
        },
    );
    assert!(scene.has_active_scroll_physics());
    for _ in 0..120 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 60.0);
        if !active {
            break;
        }
    }
    assert!(!scene.has_active_scroll_physics());

    for (idx, &sc) in scrollers.iter().enumerate() {
        let ctx = ScrollContainerCtx {
            store: &store,
            node: sc,
            viewport: (200.0, 100.0),
            offset: (0.0, 0.0),
            max_offset: (0.0, 400.0),
            allow_axes: (false, true),
            overscroll_behavior: (OverscrollBehavior::Auto, OverscrollBehavior::Auto),
            bounce_requested: true,
        };
        let mut res = ScrollDeltaResult {
            next_offset: (0.0, 0.0),
            remaining: (0.0, 40.0),
            ..Default::default()
        };
        engine.on_scroll_delta(&ctx, 0.0, 40.0, ScrollInputKind::DiscreteLines, &mut res);
        assert!(
            engine.active_count() <= MAX_ACTIVE_SCROLL_ENTRIES,
            "pool exceeded cap at container {idx}: {}",
            engine.active_count()
        );
    }
}

#[test]
fn nested_inner_scroller_rubber_bands_mid_gesture_instead_of_yanking_parent() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (outer, inner) = {
        let mut tx = store.tx();
        let outer = tx.create();
        let inner = tx.create();
        let leaf = tx.create();
        let tail = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(outer)
            .width(Length::points(300.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(outer)
            .axes(ScrollAxes::Vertical)
            .bounce(true)
            .overscroll_behavior_y(OverscrollBehavior::Auto);
        tx.edit::<Layout>(inner)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0)
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(inner)
            .axes(ScrollAxes::Vertical)
            .bounce(true)
            .overscroll_behavior_y(OverscrollBehavior::Contain);
        tx.edit::<Layout>(leaf)
            .width(Length::points(300.0))
            .height(Length::points(1200.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(tail)
            .width(Length::points(300.0))
            .height(Length::points(1200.0))
            .flex_shrink(0.0);
        tx.set_children(inner, &[leaf]);
        tx.set_children(outer, &[inner, tail]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut changes);
        (outer, inner)
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 200.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 20.0);

    // Drag inner past its top boundary in one continuous gesture: inner must rubber-band locally
    // instead of immediately yanking `outer` mid-drag.
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -10.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Started, timestamp_ms: 10 },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -60.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Moved, timestamp_ms: 26 },
    );
    assert_eq!(scene.scroll_offset(inner).1, 0.0);
    assert!(scene.scroll_overscroll(inner).1 < -5.0, "inner must rubber-band at edge");
    assert!((scene.scroll_offset(outer).1 - 200.0).abs() < 1e-3, "outer must not move mid-gesture");

    // Release and let inner spring back to rest.
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Ended, timestamp_ms: 40 },
    );
    for _ in 0..180 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 60.0);
        if !active {
            break;
        }
    }
    assert!(scene.scroll_overscroll(inner).1.abs() < 1e-3);

    // Switch `inner` to `OverscrollBehavior::Auto`: overscroll past `inner`'s boundary chains
    // cleanly into `outer`!
    {
        let mut ch = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Scroll>(inner).overscroll_behavior_y(OverscrollBehavior::Auto);
            tx.commit_into(&mut ch);
        }
        scene.commit_frame(&store, &ch);
    }
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -40.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Started, timestamp_ms: 500 },
    );
    assert!((scene.scroll_offset(outer).1 - 160.0).abs() < 1e-3, "Auto overscroll at boundary chains to outer");
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels { phase: ScrollTouchPhase::Ended, timestamp_ms: 520 },
    );
}
