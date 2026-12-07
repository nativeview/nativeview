//! Zero-allocation scroll-snap settle event tests (`ScrollPhysicsEngine::take_snapped_nodes` /
//! `LaidOutScene::last_physics_snapped_nodes`) across `PageSnap`, `FixedExtentSnap`,
//! `reduced_motion`, stationary no-spam, and mid-snap cancellation/interruption.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, ScrollInputKind, ScrollTouchPhase, TaffyStoreLayout};
use nativeview_physics::{DecaySpec, SmoothWheelSpec};
use nativeview_scroll_physics::{
    ComposedScrollBehavior, ExponentialDecayFling, FixedExtentSnap, NoFling, PageSnap,
    PooledScrollPhysics, SmoothWheel, SpringReturn,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout, Scroll, ScrollAxes, register_core_tables};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

fn build_scroller(
    axes: ScrollAxes,
    vp_w: f32,
    vp_h: f32,
    content_w: f32,
    content_h: f32,
) -> (NodeStore, LaidOutScene, NodeId) {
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

fn drag_release(
    scene: &mut LaidOutScene,
    store: &NodeStore,
    sc: NodeId,
    dx: f32,
    dy: f32,
    t0: u64,
) {
    let _ = scene.apply_scroll_chain(
        store,
        sc,
        dx,
        dy,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: t0,
        },
    );
    let _ = scene.apply_scroll_chain(
        store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Ended,
            timestamp_ms: t0 + 200,
        },
    );
}

#[test]
fn page_snap_and_fixed_extent_emit_once_on_settle_with_zero_alloc() {
    assert_counts_only_this_thread();
    let (store, mut scene, sc) =
        build_scroller(ScrollAxes::Horizontal, 300.0, 200.0, 1200.0, 200.0);
    let behavior = ComposedScrollBehavior::new()
        .with_fling(ExponentialDecayFling(DecaySpec::apple()))
        .with_snap(PageSnap)
        .with_spring(SpringReturn::apple());
    scene.set_scroll_physics(Box::new(PooledScrollPhysics::new(behavior)));
    scene.set_scroll_synthetic_momentum(true);

    // Warm up internal scratch buffers once (page 0 -> page 1).
    drag_release(&mut scene, &store, sc, 180.0, 0.0, 100);
    assert!(scene.last_physics_snapped_nodes().is_empty());
    let mut snap_fires = 0usize;
    for _ in 0..400 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
        if scene.last_physics_snapped_nodes().contains(&sc) {
            snap_fires += 1;
            assert!(!active, "snap must fire on the settle transition");
        }
        if !active {
            break;
        }
    }
    assert_eq!(snap_fires, 1, "PageSnap must emit exactly once when settling");
    assert!((scene.scroll_offset(sc).0 - 300.0).abs() < 0.5);

    // Subsequent idle step clears snapped scratch.
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    assert!(scene.last_physics_snapped_nodes().is_empty());

    // Steady-state page 1 -> page 2 must perform 0 heap allocations.
    let (steady_fires, allocs) = count_allocs(|| {
        drag_release(&mut scene, &store, sc, 180.0, 0.0, 1_000);
        let mut fires = 0usize;
        for _ in 0..400 {
            let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
            if scene.last_physics_snapped_nodes().contains(&sc) {
                fires += 1;
            }
            if !active {
                break;
            }
        }
        fires
    });
    assert_eq!(steady_fires, 1);
    assert_eq!(allocs, 0, "PageSnap settle tracking must perform 0 heap allocations");
    assert!((scene.scroll_offset(sc).0 - 600.0).abs() < 0.5);

    // FixedExtentSnap (vertical) also emits once on settle with 0 allocs.
    let (vstore, mut vscene, vsc) =
        build_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 1000.0);
    let fixed = ComposedScrollBehavior::new()
        .with_snap(FixedExtentSnap::new(80.0, 20.0))
        .with_fling(NoFling);
    vscene.set_scroll_physics(Box::new(PooledScrollPhysics::new(fixed)));

    // Warmup.
    drag_release(&mut vscene, &vstore, vsc, 0.0, 145.0, 10);
    for _ in 0..400 {
        let (active, _) = vscene.step_scroll_physics(&vstore, 1.0 / 120.0);
        if !active {
            break;
        }
    }
    assert!((vscene.scroll_offset(vsc).1 - 180.0).abs() < 0.5);

    let (fixed_fires, fixed_allocs) = count_allocs(|| {
        drag_release(&mut vscene, &vstore, vsc, 0.0, 50.0, 500);
        let mut fires = 0usize;
        for _ in 0..400 {
            let (active, _) = vscene.step_scroll_physics(&vstore, 1.0 / 120.0);
            if vscene.last_physics_snapped_nodes().contains(&vsc) {
                fires += 1;
            }
            if !active {
                break;
            }
        }
        fires
    });
    assert_eq!(fixed_fires, 1);
    assert_eq!(fixed_allocs, 0, "FixedExtentSnap settle tracking must be 0-alloc");
    assert!((vscene.scroll_offset(vsc).1 - 260.0).abs() < 0.5);
}

#[test]
fn reduced_motion_immediate_and_midflight_snap_emit_while_smooth_wheel_does_not() {
    let (store, mut scene, sc) =
        build_scroller(ScrollAxes::Horizontal, 300.0, 200.0, 1200.0, 200.0);
    let behavior = ComposedScrollBehavior::new()
        .with_snap(PageSnap)
        .with_wheel(SmoothWheel(SmoothWheelSpec::apple()))
        .with_spring(SpringReturn::apple());
    scene.set_scroll_physics(Box::new(PooledScrollPhysics::new(behavior)));

    // 1. Mid-flight Snap interrupted by set_scroll_reduced_motion(true) emits snap immediately.
    drag_release(&mut scene, &store, sc, 180.0, 0.0, 100);
    assert!(scene.has_active_scroll_physics());
    assert!(scene.last_physics_snapped_nodes().is_empty());
    assert!(scene.set_scroll_reduced_motion(true));
    assert_eq!(scene.last_physics_snapped_nodes(), &[sc]);
    assert!((scene.scroll_offset(sc).0 - 300.0).abs() < 1e-3);

    // 2. Subsequent drag release while reduced_motion == true settles immediately on Ended.
    drag_release(&mut scene, &store, sc, 180.0, 0.0, 400);
    assert!(!scene.has_active_scroll_physics());
    assert_eq!(scene.last_physics_snapped_nodes(), &[sc]);
    assert!((scene.scroll_offset(sc).0 - 600.0).abs() < 1e-3);

    // 3. SmoothWheel settled by set_scroll_reduced_motion(true) must NOT emit a snap event.
    let _ = scene.set_scroll_reduced_motion(false);
    let _ = scene.apply_scroll_chain(&store, sc, 40.0, 0.0, ScrollInputKind::DiscreteLines);
    assert!(scene.has_active_scroll_physics());
    assert!(scene.set_scroll_reduced_motion(true));
    assert!(
        scene.last_physics_snapped_nodes().is_empty(),
        "SmoothWheel settle under reduced_motion must not emit ScrollEvent::Snap"
    );
}

#[test]
fn stationary_no_spam_and_cancel_mid_snap_never_emit_snap() {
    let (store, mut scene, sc) =
        build_scroller(ScrollAxes::Horizontal, 300.0, 200.0, 1200.0, 200.0);
    let behavior = ComposedScrollBehavior::new()
        .with_snap(PageSnap)
        .with_spring(SpringReturn::apple());
    scene.set_scroll_physics(Box::new(PooledScrollPhysics::new(behavior)));

    // 1. Stationary at exact page 0 target (dist == 0.0): release must NOT spam snap.
    drag_release(&mut scene, &store, sc, 0.0, 0.0, 10);
    assert!(
        scene.last_physics_snapped_nodes().is_empty(),
        "stationary release at exact snap target must not emit snap"
    );

    // 2. Tiny displacement within SPRING_POS_EPS_PX (0.15 px, moved == true) settles immediately.
    drag_release(&mut scene, &store, sc, 0.15, 0.0, 250);
    assert!(!scene.has_active_scroll_physics());
    assert_eq!(scene.last_physics_snapped_nodes(), &[sc]);
    assert_eq!(scene.scroll_offset(sc).0, 0.0);

    // 3. Cancel mid-snap via cancel_scroll_physics must NOT emit snap.
    drag_release(&mut scene, &store, sc, 180.0, 0.0, 500);
    assert!(scene.has_active_scroll_physics());
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    assert!(scene.last_physics_snapped_nodes().is_empty());
    let _ = scene.cancel_scroll_physics(sc);
    assert!(!scene.has_active_scroll_physics());
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    assert!(
        scene.last_physics_snapped_nodes().is_empty(),
        "cancelled snap must never emit ScrollEvent::Snap"
    );

    // 4. Interrupt mid-snap with a new touch gesture Started must NOT emit snap.
    let _ = scene.set_scroll_offset_clamped(&store, sc, 0.0, 0.0);
    drag_release(&mut scene, &store, sc, 180.0, 0.0, 900);
    assert!(scene.has_active_scroll_physics());
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    let _ = scene.apply_scroll_chain(
        &store,
        sc,
        0.0,
        0.0,
        ScrollInputKind::SmoothPixels {
            phase: ScrollTouchPhase::Started,
            timestamp_ms: 1120,
        },
    );
    assert!(scene.last_physics_snapped_nodes().is_empty());
}
