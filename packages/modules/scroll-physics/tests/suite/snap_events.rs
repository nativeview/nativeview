//! Zero-allocation scroll-snap settle event tests (`ScrollPhysicsEngine::take_snapped_nodes` /
//! `LaidOutScene::last_physics_snapped_nodes`) across `PageSnap`, `FixedExtentSnap`,
//! `reduced_motion`, stationary no-spam, and mid-snap cancellation/interruption.

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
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

fn drag_release(
    scene: &mut LaidOutScene<TaffyStoreLayout>,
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
            scene.clear_physics_snapped_nodes();
        }
        if !active {
            break;
        }
    }
    assert_eq!(snap_fires, 1, "PageSnap must emit exactly once when settling");
    assert!((scene.scroll_offset(sc).0 - 300.0).abs() < 0.5);

    // Subsequent idle step stays empty after explicit drain.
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
                scene.clear_physics_snapped_nodes();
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
    vscene.clear_physics_snapped_nodes();
    assert!((vscene.scroll_offset(vsc).1 - 180.0).abs() < 0.5);

    let (fixed_fires, fixed_allocs) = count_allocs(|| {
        drag_release(&mut vscene, &vstore, vsc, 0.0, 50.0, 500);
        let mut fires = 0usize;
        for _ in 0..400 {
            let (active, _) = vscene.step_scroll_physics(&vstore, 1.0 / 120.0);
            if vscene.last_physics_snapped_nodes().contains(&vsc) {
                fires += 1;
                vscene.clear_physics_snapped_nodes();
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
    // Subsequent step must NOT silently wipe an undrained snap entry.
    let _ = scene.step_scroll_physics(&store, 1.0 / 120.0);
    assert_eq!(scene.last_physics_snapped_nodes(), &[sc]);
    scene.clear_physics_snapped_nodes();

    // 2. Subsequent drag release while reduced_motion == true settles immediately on Ended.
    drag_release(&mut scene, &store, sc, 180.0, 0.0, 400);
    assert!(!scene.has_active_scroll_physics());
    assert_eq!(scene.last_physics_snapped_nodes(), &[sc]);
    assert!((scene.scroll_offset(sc).0 - 600.0).abs() < 1e-3);
    scene.clear_physics_snapped_nodes();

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
fn stationary_no_spam_exact_landing_and_cancel_mid_snap() {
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

    // 2. Tiny 0.15px nudge off 0.0 settling back to 0.0 must correct offset silently (no false snap).
    drag_release(&mut scene, &store, sc, 0.15, 0.0, 250);
    assert!(!scene.has_active_scroll_physics());
    assert!(
        scene.last_physics_snapped_nodes().is_empty(),
        "0.15px nudge returning to drag_start_pos must stay silent"
    );
    assert_eq!(scene.scroll_offset(sc).0, 0.0);

    // 3. Clean exact-landing drag from 0.0 to 300.0 (dist == 0.0) MUST fire ScrollEvent::Snap.
    drag_release(&mut scene, &store, sc, 300.0, 0.0, 350);
    assert!(!scene.has_active_scroll_physics());
    assert_eq!(
        scene.last_physics_snapped_nodes(),
        &[sc],
        "exact landing on a new page (0.0 -> 300.0) must emit snap"
    );
    assert_eq!(scene.scroll_offset(sc).0, 300.0);
    scene.clear_physics_snapped_nodes();

    // 4. Cancel mid-snap via cancel_scroll_physics must NOT emit snap.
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

    // 5. Interrupt mid-snap with a new touch gesture Started must NOT emit snap.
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

#[test]
fn two_dimensional_staggered_snap_emits_once_after_both_axes_settle() {
    let (store, mut scene, sc) =
        build_scroller(ScrollAxes::Both, 300.0, 200.0, 1200.0, 1000.0);
    let behavior = ComposedScrollBehavior::new()
        .with_snap(PageSnap)
        .with_fling(NoFling)
        .with_spring(SpringReturn::apple());
    scene.set_scroll_physics(Box::new(PooledScrollPhysics::new(behavior)));

    // X is 5px away from page 1 (295 -> 300, settles quickly); Y is 90px away from page 1 (110 -> 200, takes longer).
    drag_release(&mut scene, &store, sc, 295.0, 110.0, 100);
    assert!(scene.has_active_scroll_physics());
    assert!(scene.last_physics_snapped_nodes().is_empty());

    let mut fires = 0usize;
    let mut fired_while_active = false;
    for _ in 0..400 {
        let (active, _) = scene.step_scroll_physics(&store, 1.0 / 120.0);
        if !scene.last_physics_snapped_nodes().is_empty() {
            fires += scene.last_physics_snapped_nodes().len();
            if active {
                fired_while_active = true;
            }
            scene.clear_physics_snapped_nodes();
        }
        if !active {
            break;
        }
    }
    assert!(!fired_while_active, "2D snap must wait until BOTH axes finish snapping");
    assert_eq!(fires, 1, "2D staggered snap must emit exactly once");
    assert!((scene.scroll_offset(sc).0 - 300.0).abs() < 0.5);
    assert!((scene.scroll_offset(sc).1 - 200.0).abs() < 0.5);
}

#[test]
fn unmounted_and_explicit_seek_nodes_suppress_pending_snaps() {
    let (mut store, mut scene, sc) =
        build_scroller(ScrollAxes::Horizontal, 300.0, 200.0, 1200.0, 200.0);
    let behavior = ComposedScrollBehavior::new()
        .with_snap(PageSnap)
        .with_fling(NoFling)
        .with_spring(SpringReturn::apple());
    scene.set_scroll_physics(Box::new(PooledScrollPhysics::new(behavior)));

    // 1. Explicit seek after a pending snap clears the stale snap entry.
    drag_release(&mut scene, &store, sc, 300.0, 0.0, 100);
    assert_eq!(scene.last_physics_snapped_nodes(), &[sc]);
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc)
            .requested_scroll_x(Some(600.0))
            .requested_scroll_seq(1);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    assert!(
        scene.last_physics_snapped_nodes().is_empty(),
        "explicit programmatic seek must purge pending snap for that node"
    );

    // 2. Unmounting a node with an undrained snap suppresses both last_physics_snapped_nodes
    //    and push_scroll_snap_events(force_emit = true).
    drag_release(&mut scene, &store, sc, 300.0, 0.0, 400);
    assert_eq!(scene.last_physics_snapped_nodes(), &[sc]);
    let mut remove_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(sc);
        tx.commit_into(&mut remove_changes);
    }
    // Even BEFORE commit_frame runs, push_scroll_snap_events(force_emit = true) must skip dead nodes.
    let mut buf = EventBatchBuf::default();
    scene.push_scroll_snap_events(
        &store,
        SurfaceId::ROOT,
        TimestampUs(1),
        &[sc],
        true,
        &mut buf,
    );
    assert!(
        buf.is_empty(),
        "push_scroll_snap_events(force_emit=true) must never emit for unmounted nodes"
    );
    scene.commit_frame(&store, &remove_changes);
    assert!(
        scene.last_physics_snapped_nodes().is_empty(),
        "commit_frame / reconcile must purge unmounted nodes from step_snapped_scratch"
    );
}
