//! Regression tests covering Wave 3.4 adversarial review findings:
//! 1. Disjoint `moved -> dirty` promotion when layout rect moves on the same frame as animation.
//! 2. `submit_nv02` host wake trigger on commit-started animation & `boot_frame0_bytes` hook seed.
//! 3. Synthetic `Visual` settle emitting `detached_owners` in a store with no `Visual` table.
//! 4. `DeclarativeMotionTickHook` channel lifecycle edge cases (`trigger_enter`, `sync_node`
//!    clearing `exit_hold`, `start_exit_on_slot` clearing old `exit_hold`/dropped channels,
//!    and timed scalar no-op guard).
//! 5. Large-tree incremental shadow correctness and 0-alloc steady-state animation ticks.

mod common;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use common::{
    find_table, make_runtime, node_has_table, read_prop, scene_dirty_indices, scene_moved_indices,
    submit_delta, table_detached_owners,
};
use nativeview_abi::ColorRgba;
use nativeview_engine::{AppBuildId, Frame0File, Frame0Meta, Viewport};
use nativeview_motion::{
    DeclarativeMotionTickHook, EasingCurve, Motion, MotionPose, SpringSpec, TransitionProperty,
    TransitionSpec, Transitions,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    core_tables_schema_hash, Layout, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::count_allocs;
use nv_runtime::{TickDemand, TickPriority};

nativeview_test_support::install_counting_allocator!();

/// Finding #1: when a node's layout rect moves on the same frame an override is active (or
/// settling), `SceneDelta` must promote it from `moved_indices` into `dirty_indices` while
/// keeping both sets strictly disjoint.
#[test]
fn layout_move_during_animation_promotes_node_from_moved_to_dirty_disjointly() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (spacer, animated) = {
        let mut tx = src.tx();
        let spacer = tx.create();
        let animated = tx.create();
        tx.set_children(NodeId::ROOT, &[spacer, animated]);
        tx.edit::<Layout>(spacer)
            .width(Length::points(100.0))
            .height(Length::percent(10.0));
        tx.edit::<Layout>(animated)
            .width(Length::points(100.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(animated).opacity(1.0);
        tx.edit::<Motion>(animated).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
        (spacer, animated)
    };

    // Start opacity animation 1.0 -> 0.2.
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(animated).opacity(0.2);
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    }
    let out = rt.tick_ex(0.05, 50).expect("mid tick");
    assert_eq!(out.demand, TickDemand::NextFrame);

    // 1. Move `animated`'s layout rect WITHOUT advancing the animation: because the published
    //    override value (`opacity == 0.8`) is unchanged, shadow-row hash diffing keeps `animated`
    //    in `moved_indices` (zero spurious dirty churn) while preserving its interpolated opacity.
    {
        let mut tx = src.tx();
        tx.edit::<Layout>(spacer).height(Length::percent(25.0));
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    }
    {
        let g = rt.acquire_scene().expect("acquire unchanged-override move");
        let v = g.view();
        let dirty = scene_dirty_indices(v);
        let moved = scene_moved_indices(v);
        let anim_idx = animated.index() as u32;
        assert!(
            moved.contains(&anim_idx) && !dirty.contains(&anim_idx),
            "unchanged override on layout move must stay in moved_indices without dirty churn; dirty={dirty:?} moved={moved:?}"
        );
        let op = read_prop(v, animated, Visual::OPACITY).expect("opacity");
        assert!((op - 0.8).abs() < 1e-3, "expected preserved 0.8 opacity, got {op}");
    }

    // 2. Move `animated`'s layout rect AND advance its animation in the SAME publish (`set_viewport`
    //    dirties layout without publishing; `tick_ex` runs layout + motion together): `SceneDelta`
    //    must promote `animated` from `moved_indices` into `dirty_indices` strictly disjointly.
    rt.set_viewport(Viewport {
        width: 320.0,
        height: 400.0,
        scale_factor: 1.0,
    })
    .expect("resize viewport");
    let out2 = rt.tick_ex(0.05, 100).expect("layout + motion tick");
    assert_eq!(out2.demand, TickDemand::NextFrame);

    let g = rt.acquire_scene().expect("acquire");
    let v = g.view();
    let dirty = scene_dirty_indices(v);
    let moved = scene_moved_indices(v);
    let anim_idx = animated.index() as u32;
    assert!(
        dirty.contains(&anim_idx),
        "animating node whose layout rect also moved in the same publish must be in dirty_indices; dirty={dirty:?} moved={moved:?}"
    );
    assert!(
        !moved.contains(&anim_idx),
        "promoted node must not remain in moved_indices (strictly disjoint); moved={moved:?}"
    );
    let op2 = read_prop(v, animated, Visual::OPACITY).expect("opacity2");
    assert!((op2 - 0.6).abs() < 1e-3, "expected advanced 0.6 opacity, got {op2}");
    drop(g);
}

/// Finding #3a: `submit_nv02` must trigger the host wake callback when a tick hook transitions
/// from Idle to NextFrame inside `on_commit`.
#[test]
fn submit_nv02_wakes_host_when_on_commit_starts_animation() {
    let mut rt = make_runtime();
    let wakes = Arc::new(AtomicU32::new(0));
    let wakes_cb = Arc::clone(&wakes);
    rt.set_wake_callback(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    }));

    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(n).opacity(1.0);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
        n
    };
    wakes.store(0, Ordering::Relaxed);

    // Paint-only mutation starting a declarative transition must wake the idle host.
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node).opacity(0.0);
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    }
    assert!(
        wakes.load(Ordering::Relaxed) >= 1,
        "submit_nv02 must wake host when on_commit starts a declarative animation"
    );
}

/// Finding #3b: `boot_frame0_bytes` must seed `DeclarativeMotionTickHook` via `on_commit` so the
/// very first wire mutation after Frame-0 boot animates smoothly instead of snapping.
#[test]
fn boot_frame0_bytes_seeds_motion_hook_baseline_for_first_mutation() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();

    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(100.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(n).opacity(1.0);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        // Prime `WireEncoder` with frame 1 so the subsequent delta encodes frame 2 cleanly.
        let mut prime = Vec::new();
        enc.encode(&src, &changes, &mut prime);
        n
    };

    let meta = Frame0Meta {
        table_schema_hash: core_tables_schema_hash(),
        app_build_id: AppBuildId(42),
        env_hash: 99,
    };
    let envelope = Frame0File::encode(&src, meta).expect("encode frame0");
    rt.boot_frame0_bytes(&envelope, 42, 99)
        .expect("boot_frame0_bytes");

    // First delta after Frame-0 boot mutates opacity 1.0 -> 0.0: must interpolate, not snap.
    let mut delta_buf = Vec::new();
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node).opacity(0.0);
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut delta_buf, &mut rt);
    }

    let g = rt.acquire_scene().expect("acquire after delta");
    let start_op = read_prop(g.view(), node, Visual::OPACITY).expect("opacity");
    assert!(
        (start_op - 1.0).abs() < 1e-3,
        "first mutation after Frame-0 boot must start from Frame-0 baseline 1.0, got {start_op}"
    );
    drop(g);

    let out = rt.tick_ex(0.1, 100).expect("mid tick");
    assert_eq!(out.demand, TickDemand::NextFrame);
    let g = rt.acquire_scene().expect("acquire mid");
    let mid_op = read_prop(g.view(), node, Visual::OPACITY).expect("mid opacity");
    assert!(
        mid_op > 0.3 && mid_op < 0.7,
        "expected mid-flight opacity ~0.5, got {mid_op}"
    );
}

/// Finding #4: settling a synthetic `Visual` override in a store that never allocated a `Visual`
/// table must still publish a `Visual` `NvTableView` carrying `detached_owners == [node]`.
#[test]
fn synthetic_visual_settle_emits_detached_owners_without_store_visual_table() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    // Node has ONLY Layout + Motion — NO Visual table anywhere in the store.
    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(60.0))
            .height(Length::points(30.0));
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 100).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
        n
    };

    // Trigger synthetic Visual enter (opacity 0.0 -> default 1.0).
    handle.trigger_enter(node, MotionPose::new().opacity(0.0));
    rt.tick_ex(0.016, 16).expect("start enter");
    {
        let g = rt.acquire_scene().expect("acquire enter");
        assert!(node_has_table::<Visual>(g.view(), node));
        assert!(read_prop(g.view(), node, Visual::OPACITY).expect("op") < 0.05);
    }

    // Advance past 100ms so synthetic Visual settles on a store with NO Visual table.
    let out = rt.tick_ex(0.2, 216).expect("settle");
    assert_eq!(out.demand, TickDemand::Idle);
    let g = rt.acquire_scene().expect("acquire settle");
    assert!(
        !node_has_table::<Visual>(g.view(), node),
        "table_set bit must clear after synthetic Visual settles"
    );
    assert!(
        find_table::<Visual>(g.view()).is_some(),
        "synthetic Visual settle must still publish an empty Visual table view for detached_owners"
    );
    assert!(
        table_detached_owners::<Visual>(g.view()).contains(&node),
        "Visual detached_owners must contain settled synthetic node"
    );
}

/// Finding #5: `trigger_enter` ignores prior in-flight spring position/velocity and honors explicit
/// `from`; `from == dst` cancels an in-flight animation and emits settled; `sync_node` clearing an
/// `exit_hold` detaches held synthetic tables; `trigger_exit` clears prior `exit_hold` and drops
/// channels lacking a `TransitionSpec` cleanly; timed scalar no-op returns Idle immediately.
#[test]
fn declarative_channel_lifecycle_edge_cases() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(100.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(n)
            .opacity(1.0)
            .background(Rgba::rgb(20, 40, 60));
        // Opacity: spring, Transform: timed, Background: NO spec.
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::spring(TransitionProperty::Opacity, SpringSpec::snappy()),
            TransitionSpec::new(TransitionProperty::Transform, 100).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
        n
    };

    // 5a-1: Start an in-flight spring 1.0 -> 0.8, advance a bit, then trigger_enter(from=0.0).
    // Enter MUST start at explicit `from = 0.0`, NOT at the old spring's ~0.9 position!
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node).opacity(0.8);
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    }
    rt.tick_ex(0.016, 16).expect("spring step");
    handle.trigger_enter(node, MotionPose::new().opacity(0.0));
    rt.tick_ex(0.016, 32).expect("enter start");
    {
        let g = rt.acquire_scene().expect("acquire enter start");
        let op = read_prop(g.view(), node, Visual::OPACITY).expect("op");
        assert!(
            op.abs() < 1e-3,
            "trigger_enter must start from explicit `from=0.0`, not in-flight spring pos (got {op})"
        );
    }

    // 5a-2: trigger_enter with `from == dst` (0.8) while spring is active must cancel it cleanly.
    handle.trigger_enter(node, MotionPose::new().opacity(0.8));
    let out = rt.tick_ex(0.016, 48).expect("cancel via from==dst");
    assert_eq!(out.demand, TickDemand::Idle);
    {
        let g = rt.acquire_scene().expect("acquire cancelled");
        let op = read_prop(g.view(), node, Visual::OPACITY).expect("op");
        assert!((op - 0.8).abs() < 1e-3);
    }

    // 5b: Put node into synthetic Transform exit_hold, then change background in NodeStore
    // (`sync_node` runs). The cleared Transform exit_hold MUST emit detached_owners for Transform!
    handle.trigger_exit(
        node,
        MotionPose::new().transform(Transform2D::scale(0.5)),
    );
    rt.tick_ex(0.016, 64).expect("exit start");
    let out = rt.tick_ex(0.2, 264).expect("exit hold");
    assert_eq!(out.demand, TickDemand::Idle);
    {
        let g = rt.acquire_scene().expect("acquire hold");
        assert!(node_has_table::<Transform>(g.view(), node));
    }
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node)
            .background(Rgba::rgb(200, 10, 10));
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    }
    {
        let g = rt.acquire_scene().expect("acquire post-sync");
        assert!(!node_has_table::<Transform>(g.view(), node));
        assert!(
            table_detached_owners::<Transform>(g.view()).contains(&node),
            "sync_node clearing exit_hold must emit detached_owners for held Transform"
        );
    }

    // 5c: Put node back in Transform exit_hold, then trigger_exit with opacity-only (no transform).
    // Pre-existing Transform exit_hold MUST NOT leak into the new opacity exit!
    handle.trigger_exit(
        node,
        MotionPose::new().transform(Transform2D::scale(0.5)),
    );
    rt.tick_ex(0.016, 280).expect("hold2 start");
    rt.tick_ex(0.2, 480).expect("hold2 settle");
    handle.trigger_exit(node, MotionPose::new().opacity(0.1));
    rt.tick_ex(0.016, 496).expect("opacity exit start");
    {
        let g = rt.acquire_scene().expect("acquire opacity exit");
        assert!(
            !node_has_table::<Transform>(g.view(), node),
            "old Transform exit_hold must not leak into new opacity-only exit"
        );
        assert!(
            table_detached_owners::<Transform>(g.view()).contains(&node),
            "replacing Transform exit_hold must emit Transform detached_owners"
        );
    }
    // Settle the opacity exit cleanly.
    rt.tick_ex(1.0, 1500).expect("settle opacity exit");
    handle.cancel_exit(node);
    rt.tick_ex(0.016, 1516).expect("cancel exit");

    // 5d: Timed scalar transition with from == target must not spin for the full duration.
    let mut rt2 = make_runtime();
    let hook2 = DeclarativeMotionTickHook::new();
    let handle2 = hook2.handle();
    let (_id2, waker2) = rt2
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook2))
        .expect("add hook2");
    handle2.bind_waker(waker2);
    let mut src2 = NodeStore::new();
    let mut ch2 = ChangeSet::default();
    let mut enc2 = WireEncoder::default();
    let mut buf2 = Vec::new();
    let n2 = {
        let mut tx = src2.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(50.0))
            .height(Length::points(50.0));
        tx.edit::<Visual>(n).opacity(0.5);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 500).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut ch2);
        submit_delta(&src2, &ch2, &mut enc2, &mut buf2, &mut rt2);
        n
    };
    handle2.trigger_exit(n2, MotionPose::new().opacity(0.5));
    let out = rt2.tick_ex(0.016, 16).expect("noop timed exit");
    assert_eq!(
        out.demand,
        TickDemand::Idle,
        "timed scalar transition with from == target must immediately settle/hold without spinning"
    );
}

/// Finding #7: large-scene (2,048 nodes, 1 animated node) incremental shadow correctness + zero
/// heap allocations across 20 steady-state 120 Hz frames (proving O(active) restore & exact
/// untouched-node preservation across Visual + synthetic Transform + synthetic Typography).
#[test]
fn large_scene_incremental_shadow_zero_alloc_and_preserves_untouched_nodes() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let (_id, waker) = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    const N: usize = 2048;
    let mut children = Vec::with_capacity(N);
    {
        let mut tx = src.tx();
        let tr = Transitions::new([TransitionSpec::all(400).easing(EasingCurve::Linear)]);
        for i in 0..N {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(10.0))
                .height(Length::points(10.0));
            tx.edit::<Visual>(n).opacity(if i == 0 { 1.0 } else { 0.75 });
            if i == 0 {
                tx.edit::<Motion>(n).transitions(Some(&tr));
            }
            if i == 1024 {
                tx.edit::<Transform>(n).translate_x(33.0);
                tx.edit::<Typography>(n).color(Rgba::rgb(10, 20, 30));
            }
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
        submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    }

    let animated = children[0];
    let untouched = children[1024];

    // Animate node 0 across Visual + synthetic Transform + synthetic Typography.
    handle.trigger_enter(
        animated,
        MotionPose::new()
            .opacity(0.0)
            .transform(Transform2D::translate(100.0, 0.0))
            .text_color(ColorRgba::rgb(255, 0, 0)),
    );

    // Warm up 2 frames so all grow-only buffers reach steady capacity.
    rt.tick_ex(0.008, 8).expect("warm 1");
    rt.tick_ex(0.008, 16).expect("warm 2");

    // 20 steady-state 120 Hz frames must allocate ZERO bytes while incrementally patching node 0.
    let ((), allocs) = count_allocs(|| {
        for step in 0..20u64 {
            let out = rt.tick_ex(0.008, 24 + step * 8).expect("steady tick");
            assert!(out.changed);
            assert_eq!(out.demand, TickDemand::NextFrame);
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state 120 Hz incremental shadow frames must perform 0 heap allocations, got {allocs}"
    );

    // Untouched node 1024 must remain bit-for-bit intact; animated node 0 must be mid-flight.
    {
        let g = rt.acquire_scene().expect("acquire mid");
        let v = g.view();
        assert!((read_prop(v, untouched, Visual::OPACITY).unwrap() - 0.75).abs() < 1e-4);
        assert!((read_prop(v, untouched, Transform::TRANSLATE_X).unwrap() - 33.0).abs() < 1e-4);
        assert_eq!(
            read_prop(v, untouched, Typography::COLOR).unwrap(),
            Rgba::rgb(10, 20, 30)
        );
        let anim_op = read_prop(v, animated, Visual::OPACITY).unwrap();
        assert!(anim_op > 0.2 && anim_op < 0.8, "got {anim_op}");
        assert!(node_has_table::<Transform>(v, animated));
        assert!(node_has_table::<Typography>(v, animated));
    }

    // Settle (`clamp_dt_s` caps each tick to 100ms, so step 4×100ms past 400ms duration)
    // and verify node 0 detaches synthetic Transform & Typography cleanly.
    let mut out = rt.tick_ex(0.1, 300).expect("settle 1");
    for k in 1..=3u64 {
        if out.demand == TickDemand::Idle {
            break;
        }
        out = rt.tick_ex(0.1, 300 + k * 100).expect("settle step");
    }
    assert_eq!(out.demand, TickDemand::Idle);
    let g = rt.acquire_scene().expect("acquire settled");
    let v = g.view();
    assert!((read_prop(v, animated, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);
    assert!(!node_has_table::<Transform>(v, animated));
    assert!(!node_has_table::<Typography>(v, animated));
    assert!((read_prop(v, untouched, Transform::TRANSLATE_X).unwrap() - 33.0).abs() < 1e-4);
}
