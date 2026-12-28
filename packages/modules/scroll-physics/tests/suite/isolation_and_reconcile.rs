//! Regression tests for top-layer overlay isolation, mid-bounce layout anchoring, 2D snap
//! `out_clamped` reporting, and ancestor momentum chaining with `NoFling`.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, ScrollInputKind, ScrollTouchPhase, TaffyStoreLayout};
use nativeview_scroll_physics::{
    ComposedScrollBehavior, NoFling, PlatformScrollPhysics, ScrollBoundaryMode, ScrollPhysics,
    ScrollSnapMode,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    FlexDirection, Layout, Overlay, OverlayFlags, OverlayLayer, OverscrollBehavior, Position,
    Scroll, ScrollAxes, register_core_tables,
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
fn top_layer_overlay_isolates_momentum_chaining_and_gesture_start_catch() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (bg_scroll, ov_scroll, ov_shell, inner_in_ov) = {
        let mut tx = store.tx();
        let bg_scroll = tx.create();
        let bg_content = tx.create();
        let ov_scroll = tx.create();
        let ov_content = tx.create();
        let ov_shell = tx.create();
        let inner_in_ov = tx.create();
        let inner_content = tx.create();

        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(400.0));
        tx.edit::<Layout>(bg_scroll)
            .width(Length::points(400.0))
            .height(Length::points(400.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(bg_scroll)
            .axes(ScrollAxes::Vertical)
            .bounce(true)
            .overscroll_behavior_y(OverscrollBehavior::Auto);
        tx.edit::<Layout>(bg_content)
            .width(Length::points(400.0))
            .height(Length::points(2000.0))
            .flex_shrink(0.0);

        tx.edit::<Layout>(ov_scroll)
            .position(Position::Fixed)
            .width(Length::points(240.0))
            .height(Length::points(180.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Overlay>(ov_scroll)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        tx.edit::<Scroll>(ov_scroll)
            .axes(ScrollAxes::Vertical)
            .bounce(true)
            .overscroll_behavior_y(OverscrollBehavior::Auto);
        tx.edit::<Layout>(ov_content)
            .width(Length::points(240.0))
            .height(Length::points(800.0))
            .flex_shrink(0.0);

        tx.edit::<Layout>(ov_shell)
            .position(Position::Fixed)
            .width(Length::points(240.0))
            .height(Length::points(180.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Overlay>(ov_shell)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN);
        tx.edit::<Layout>(inner_in_ov)
            .width(Length::points(240.0))
            .height(Length::points(180.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(inner_in_ov)
            .axes(ScrollAxes::Vertical)
            .bounce(true)
            .overscroll_behavior_y(OverscrollBehavior::Auto);
        tx.edit::<Layout>(inner_content)
            .width(Length::points(240.0))
            .height(Length::points(800.0))
            .flex_shrink(0.0);

        tx.set_children(ov_scroll, &[ov_content]);
        tx.set_children(inner_in_ov, &[inner_content]);
        tx.set_children(ov_shell, &[inner_in_ov]);
        tx.set_children(bg_scroll, &[bg_content, ov_scroll, ov_shell]);
        tx.set_children(NodeId::ROOT, &[bg_scroll]);
        tx.commit_into(&mut changes);
        (bg_scroll, ov_scroll, ov_shell, inner_in_ov)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 400.0,
        height: 400.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);
    assert!(scene.resolved_overlay(ov_scroll).is_some());
    assert!(scene.resolved_overlay(ov_shell).is_some());

    // 1. Flinging `ov_scroll` or `inner_in_ov` past top edge must NOT chain into `bg_scroll`.
    let _ = scene.set_scroll_offset_clamped(&store, bg_scroll, 0.0, 500.0);
    for (idx, target) in [ov_scroll, inner_in_ov].into_iter().enumerate() {
        let base_t = 10 + (idx as u64) * 100;
        let _ = scene.set_scroll_offset_clamped(&store, target, 0.0, 25.0);
        let _ = scene.apply_scroll_chain(
            &store,
            target,
            0.0,
            -10.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: base_t,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            target,
            0.0,
            -14.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: base_t + 8,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            target,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: base_t + 10,
            },
        );
        settle(&mut scene, &store);
        assert_eq!(scene.scroll_offset(target).1, 0.0);
        assert!(
            (scene.scroll_offset(bg_scroll).1 - 500.0).abs() < 1e-3,
            "momentum inside overlay leaked into background scroller: {}",
            scene.scroll_offset(bg_scroll).1
        );
    }

    // 2. Starting a gesture inside either top-layer overlay must NOT freeze `bg_scroll` momentum.
    for target in [ov_scroll, inner_in_ov] {
        let _ = scene.set_scroll_offset_clamped(&store, bg_scroll, 0.0, 200.0);
        let _ = scene.apply_scroll_chain(
            &store,
            bg_scroll,
            0.0,
            20.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 300,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            bg_scroll,
            0.0,
            40.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Moved,
                timestamp_ms: 316,
            },
        );
        let _ = scene.apply_scroll_chain(
            &store,
            bg_scroll,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 320,
            },
        );
        assert!(scene.has_active_scroll_physics());
        let bg_before = scene.scroll_offset(bg_scroll).1;

        let _ = scene.apply_scroll_chain(
            &store,
            target,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Started,
                timestamp_ms: 330,
            },
        );
        for _ in 0..30 {
            let _ = scene.step_scroll_physics(&store, 1.0 / 60.0);
        }
        let bg_after = scene.scroll_offset(bg_scroll).1;
        assert!(
            bg_after > bg_before + 100.0,
            "gesture start inside overlay froze background scroller: before={bg_before}, after={bg_after}"
        );
        let _ = scene.apply_scroll_chain(
            &store,
            target,
            0.0,
            0.0,
            ScrollInputKind::SmoothPixels {
                phase: ScrollTouchPhase::Ended,
                timestamp_ms: 400,
            },
        );
        settle(&mut scene, &store);
    }
}

#[test]
fn mid_bounce_layout_anchoring_preserves_rubber_band_overscroll() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sc, wrapper, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let wrap = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical).bounce(true);
        tx.edit::<Layout>(wrap)
            .width(Length::points(300.0))
            .flex_direction(FlexDirection::Column)
            .flex_shrink(0.0);
        let mut items = Vec::new();
        for _ in 0..18 {
            let item = tx.create();
            tx.edit::<Layout>(item)
                .width(Length::points(300.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            items.push(item);
        }
        tx.set_children(wrap, &items);
        tx.set_children(sc, &[wrap]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, wrap, items)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);

    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 700.0);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        120.0,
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
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    let ov_before_prepend = scene.scroll_overscroll(sc).1;
    assert!(ov_before_prepend > 10.0 && ov_before_prepend < 80.0);

    // Prepend 200px above visible items while mid-bounce (`anchor_delta = +200.0`).
    {
        let mut tx = store.tx();
        let mut prepended = Vec::new();
        for _ in 0..4 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(300.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            prepended.push(n);
        }
        prepended.extend_from_slice(&items);
        items = prepended;
        tx.set_children(wrapper, &items);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    assert!((scene.scroll_offset(sc).1 - 900.0).abs() <= 1.0);

    let mut prev_ov = ov_before_prepend;
    for _ in 0..300 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
        let cur_ov = scene.scroll_overscroll(sc).1;
        assert!(
            cur_ov >= -1e-4 && cur_ov <= prev_ov + 1e-3,
            "mid-bounce prepend inflated/jumped overscroll: prev={prev_ov}, cur={cur_ov}"
        );
        prev_ov = cur_ov;
        if !active {
            break;
        }
    }
    assert!(!scene.has_active_scroll_physics());
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);
}

#[test]
fn two_d_x_overscroll_plus_immediate_y_snap_reports_clamped_changed() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let sc = {
        let mut tx = store.tx();
        let sc = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(300.0));
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Both).bounce(true);
        tx.edit::<ScrollPhysics>(sc)
            .boundary(ScrollBoundaryMode::Bounce)
            .snap_mode(ScrollSnapMode::Page);
        tx.edit::<Layout>(child)
            .width(Length::points(1200.0))
            .height(Length::points(1200.0))
            .flex_shrink(0.0);
        tx.set_children(sc, &[child]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 300.0,
        height: 300.0,
        scale_factor: 1.0,
    });
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::apple()));
    scene.set_scroll_reduced_motion(true);
    scene.commit_frame(&store, &changes);

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        -80.0,
        180.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    assert!(scene.scroll_overscroll(sc).0 < -10.0);
    assert!((scene.scroll_offset(sc).1 - 180.0).abs() < 1e-3);

    let out = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 200,
        },
    );
    assert!(scene.scroll_overscroll(sc).0 < -10.0);
    assert!((scene.scroll_offset(sc).1 - 300.0).abs() < 1e-3);
    assert!(out.any_clamped_changed);
    assert!(
        scene.last_scroll_chain_clamped_changed().contains(&sc),
        "2D container with X overscroll + immediate Y snap must report in last_scroll_chain_clamped_changed()"
    );
}

#[test]
fn momentum_chain_bails_out_when_ancestor_has_no_decay() {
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
        tx.edit::<ScrollPhysics>(inner)
            .deceleration_per_ms(nativeview_scroll_physics::ScrollDecelerationPerMs(0.998));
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
    let no_fling = ComposedScrollBehavior::new().with_fling(NoFling);
    scene.set_scroll_physics(Box::new(no_fling.into_engine()));
    scene.set_scroll_synthetic_momentum(true);
    scene.commit_frame(&store, &changes);
    let _ = scene.set_scroll_offset_clamped(&store, outer, 0.0, 400.0);
    let _ = scene.set_scroll_offset_clamped(&store, inner, 0.0, 22.0);

    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 10,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        -10.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 18,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        inner,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 20,
        },
    );

    let (active, _) = scene.step_scroll_physics(&store, 1.0 / 60.0);
    assert!(!active);
    assert_eq!(scene.scroll_offset(inner).1, 0.0);
    assert!(
        (scene.scroll_offset(outer).1 - 400.0).abs() < 1e-3,
        "ancestor with decay == None must not scroll"
    );
    assert!(
        !scene.last_physics_visual_changed().contains(&outer),
        "ancestor with decay == None must bail out before pushing to out_visual"
    );
}
