//! Composable Flutter-style [`ScrollBehavior`] decorator stacking tests:
//! `RubberBandBoundary + ExponentialDecayFling + PageSnap + SmoothWheel`,
//! `FixedExtentSnap`, zero-heap inline `DetentSnap`, and `ClampBoundary + NoFling + InstantWheel`.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, ScrollInputKind, ScrollTouchPhase, TaffyStoreLayout};
use nativeview_physics::{DecaySpec, RubberBandSpec, SmoothWheelSpec};
use nativeview_scroll_physics::{
    ClampBoundary, ComposedScrollBehavior, DetentSnap, ExponentialDecayFling, FixedExtentSnap,
    InstantWheel, NoFling, PageSnap, PooledScrollPhysics, RubberBandBoundary, SmoothWheel,
    SpringReturn,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout, Scroll, ScrollAxes, register_core_tables};

fn build_scroller(
    axes: ScrollAxes,
    vp_w: f32,
    vp_h: f32,
    content_w: f32,
    content_h: f32,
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
        tx.edit::<Scroll>(sc).axes(axes);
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
    scene.commit_frame(&store, &changes);
    let _ = scene.reconcile_scroll_offsets(&store);
    (store, scene, sc)
}

fn drag_and_release(
    scene: &mut LaidOutScene<TaffyStoreLayout>,
    store: &NodeStore,
    sc: NodeId,
    dx_start: f32,
    dy_start: f32,
    dx_move: f32,
    dy_move: f32,
) {
    let _ = scene.apply_scroll_chain(
        store,
        sc,
        dx_start,
        dy_start,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 100,
        },
    );
    let _ = scene.apply_scroll_chain(
        store,
        sc,
        dx_move,
        dy_move,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Moved,
            timestamp_ms: 116,
        },
    );
    let _ = scene.apply_scroll_chain(
        store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 120,
        },
    );
}

fn settle(scene: &mut LaidOutScene<TaffyStoreLayout>, store: &NodeStore) {
    for _ in 0..400 {
        let (active, _) = scene.step_scroll_physics(store, 1.0 / 120.0);
        if !active {
            break;
        }
    }
    assert!(!scene.has_active_scroll_physics(), "animation failed to settle");
}

#[test]
fn composable_rubber_band_decay_page_snap_and_smooth_wheel() {
    let (store, mut scene, sc) =
        build_scroller(ScrollAxes::Horizontal, 300.0, 200.0, 1200.0, 200.0);
    let behavior = ComposedScrollBehavior::new()
        .with_boundary(RubberBandBoundary(RubberBandSpec::APPLE))
        .with_fling(ExponentialDecayFling(DecaySpec::apple()))
        .with_snap(PageSnap)
        .with_wheel(SmoothWheel(SmoothWheelSpec::apple()))
        .with_spring(SpringReturn::apple());
    scene.set_scroll_physics(Box::new(behavior.into_engine()));
    scene.set_scroll_synthetic_momentum(true);

    drag_and_release(&mut scene, &store, sc, -90.0, 0.0, 0.0, 0.0);
    assert!(scene.scroll_overscroll(sc).0 < -10.0);
    settle(&mut scene, &store);
    assert_eq!(scene.scroll_overscroll(sc).0, 0.0);

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        180.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 200,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 400,
        },
    );
    assert!(scene.has_active_scroll_physics());
    settle(&mut scene, &store);
    assert!((scene.scroll_offset(sc).0 - 300.0).abs() < 0.5);

    drag_and_release(&mut scene, &store, sc, 10.0, 0.0, 20.0, 0.0);
    settle(&mut scene, &store);
    let x = scene.scroll_offset(sc).0;
    assert!((x - 600.0).abs() < 0.5 || (x - 900.0).abs() < 0.5);
}

#[test]
fn composable_fixed_extent_snap_and_detent_snap_zero_heap() {
    let (store, mut scene, sc) =
        build_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 1000.0);
    let fixed = ComposedScrollBehavior::new()
        .with_snap(FixedExtentSnap::new(80.0, 20.0))
        .with_fling(NoFling);
    scene.set_scroll_physics(Box::new(PooledScrollPhysics::new(fixed)));

    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        145.0,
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
    settle(&mut scene, &store);
    assert!((scene.scroll_offset(sc).1 - 180.0).abs() < 0.5);

    let detents = DetentSnap::new(&[420.0, 0.0, 160.0]);
    assert_eq!(detents.stops(), &[0.0, 160.0, 420.0]);
    let detent_behavior = ComposedScrollBehavior::new()
        .with_snap(detents)
        .with_fling(NoFling);
    scene.set_scroll_physics(Box::new(detent_behavior.into_engine()));

    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 0.0);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        310.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 300,
        },
    );
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: 500,
        },
    );
    settle(&mut scene, &store);
    assert!((scene.scroll_offset(sc).1 - 420.0).abs() < 0.5);
}

#[test]
fn composable_clamp_no_fling_instant_wheel_produces_zero_animations() {
    let (store, mut scene, sc) =
        build_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 1000.0);
    let rigid = ComposedScrollBehavior::new()
        .with_boundary(ClampBoundary)
        .with_fling(NoFling)
        .with_wheel(InstantWheel);
    scene.set_scroll_physics(Box::new(rigid.into_engine()));
    scene.set_scroll_synthetic_momentum(true);

    let out = scene.apply_scroll_chain(&store, sc, 0.0, 80.0, ScrollInputKind::DiscreteLines);
    assert!(out.consumed_y && out.any_clamped_changed && !out.active_physics);
    assert!((scene.scroll_offset(sc).1 - 80.0).abs() < 1e-3);

    drag_and_release(&mut scene, &store, sc, 0.0, -200.0, 0.0, -40.0);
    assert_eq!(scene.scroll_offset(sc).1, 0.0);
    assert_eq!(scene.scroll_overscroll(sc).1, 0.0);
    assert!(!scene.has_active_scroll_physics());

    drag_and_release(&mut scene, &store, sc, 0.0, 10.0, 0.0, 50.0);
    assert!(!scene.has_active_scroll_physics());
}
