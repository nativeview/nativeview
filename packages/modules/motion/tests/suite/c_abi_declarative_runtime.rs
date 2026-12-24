//! Live C-ABI end-to-end tests for `DeclarativeMotionTickHook` registered as an `AppTickHook`
//! vtable through `nv_runtime_get_interface` (`NvRuntimeApi::add_tick_hook`,
//! `set_reduced_motion`, `remove_tick_hook`), including a `CountingAlloc` zero-allocation
//! steady-state proof.

use super::common::{
    empty_tick_hook_vtable, read_prop, scene_dirty_indices, scene_moved_indices, scene_rect,
    table_dirty_owners, CAbiRuntime,
};
use nativeview_abi::{
    NvCommitView, NvRuntimeStatus, NvTickHookVtable, NV_TICK_DEMAND_IDLE, NV_TICK_DEMAND_NEXT_FRAME,
};
use nativeview_motion::{
    EasingCurve, Motion, SpringSpec, TransitionProperty, TransitionSpec, Transitions,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, Layout, Position, Responsive, Transform, Typography, Visual,
};
use nativeview_test_support::count_allocs;
use std::sync::atomic::{AtomicU32, Ordering};

#[test]
fn c_abi_declarative_motion_interpolates_respects_reduced_motion_and_idles() {
    let rt = CAbiRuntime::new();
    let hook_id = rt.install_motion();

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (box_node, opt_out_node) = {
        let mut tx = src.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        for n in [a, b] {
            tx.edit::<Layout>(n)
                .width(Length::points(100.0))
                .height(Length::points(40.0));
        }
        tx.edit::<Visual>(a)
            .opacity(0.2)
            .border_radius(4.0)
            .background(Rgba::rgb(20, 40, 80));
        tx.edit::<Typography>(a).color(Rgba::rgb(0, 0, 0));
        tx.edit::<Transform>(a).translate_x(0.0);
        tx.edit::<Motion>(a).transitions(Some(&Transitions::new([
            TransitionSpec::all(200).easing(EasingCurve::Linear),
        ])));

        tx.edit::<Visual>(b).opacity(0.0);
        tx.edit::<Motion>(b).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 200)
                .easing(EasingCurve::Linear)
                .reduced_motion_instant(false),
        ])));
        tx.commit_into(&mut changes);
        (a, b)
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);

    let o0 = rt.tick_ex(1.0 / 60.0, 0);
    assert_eq!(o0.demand, NV_TICK_DEMAND_IDLE);
    assert_eq!(o0.changed, 0);

    // Mutate targets on both nodes.
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(box_node)
            .opacity(1.0)
            .border_radius(24.0)
            .background(Rgba::rgb(220, 140, 80));
        tx.edit::<Typography>(box_node).color(Rgba::rgb(200, 100, 50));
        tx.edit::<Transform>(box_node).translate_x(100.0);
        tx.edit::<Visual>(opt_out_node).opacity(1.0);
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);

    // Commit frame holds start pose (no 1-frame flash).
    rt.with_scene(|v| {
        assert!((read_prop(v, box_node, Visual::OPACITY).unwrap() - 0.2).abs() < 1e-4);
        assert!((read_prop(v, box_node, Transform::TRANSLATE_X).unwrap() - 0.0).abs() < 1e-4);
        assert!((read_prop(v, opt_out_node, Visual::OPACITY).unwrap() - 0.0).abs() < 1e-4);
    });

    // Advance 50 ms (25% of 200 ms linear).
    let o1 = rt.tick_ex(0.05, 50);
    assert_eq!(o1.changed, 1);
    assert_eq!(o1.demand, NV_TICK_DEMAND_NEXT_FRAME);
    rt.with_scene(|v| {
        assert!((read_prop(v, box_node, Visual::OPACITY).unwrap() - 0.4).abs() < 1e-3);
        assert!((read_prop(v, box_node, Visual::BORDER_RADIUS).unwrap() - 9.0).abs() < 1e-2);
        assert!((read_prop(v, box_node, Transform::TRANSLATE_X).unwrap() - 25.0).abs() < 1e-2);
        assert_eq!(read_prop(v, box_node, Typography::COLOR).unwrap(), Rgba::rgb(50, 25, 13));
        assert!((read_prop(v, opt_out_node, Visual::OPACITY).unwrap() - 0.25).abs() < 1e-3);
    });

    // Enable live OS prefers-reduced-motion: box_node snaps immediately on next tick, while
    // opt_out_node (`reduced_motion_instant(false)`) keeps animating smoothly!
    rt.set_reduced_motion(true);
    let o2 = rt.tick_ex(0.05, 100);
    assert_eq!(o2.changed, 1);
    assert_eq!(o2.demand, NV_TICK_DEMAND_NEXT_FRAME);
    rt.with_scene(|v| {
        assert!((read_prop(v, box_node, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);
        assert!((read_prop(v, box_node, Transform::TRANSLATE_X).unwrap() - 100.0).abs() < 1e-4);
        assert_eq!(read_prop(v, box_node, Typography::COLOR).unwrap(), Rgba::rgb(200, 100, 50));
        assert!((read_prop(v, opt_out_node, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
    });

    // Finish opt_out_node; demand drops to Idle.
    let o3 = rt.tick_ex(0.15, 250);
    assert_eq!(o3.changed, 1);
    assert_eq!(o3.demand, NV_TICK_DEMAND_IDLE);
    rt.with_scene(|v| {
        assert!((read_prop(v, opt_out_node, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);
    });

    // Remove hook once (Ok), twice (NotFound).
    assert_eq!(rt.remove_hook(hook_id), NvRuntimeStatus::Ok.as_i32());
    assert_eq!(rt.remove_hook(hook_id), NvRuntimeStatus::NotFound.as_i32());
}

#[test]
fn c_abi_late_hook_install_seeds_preexisting_live_nodes() {
    let rt = CAbiRuntime::new();
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    // Commit initial scene BEFORE installing the motion hook (mirrors hosts that attach hooks
    // lazily after initial hydration).
    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(n).opacity(0.1);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        n
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);

    let _hook_id = rt.install_motion();

    // Subsequent target change must animate immediately from 0.1 -> 0.9.
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node).opacity(0.9);
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    rt.with_scene(|v| {
        assert!((read_prop(v, node, Visual::OPACITY).unwrap() - 0.1).abs() < 1e-4);
    });
    let o = rt.tick_ex(0.1, 100);
    assert_eq!(o.demand, NV_TICK_DEMAND_NEXT_FRAME);
    rt.with_scene(|v| {
        assert!((read_prop(v, node, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-3);
    });
}

#[test]
fn c_abi_declarative_motion_zero_alloc_in_steady_state_active_and_idle() {
    let rt = CAbiRuntime::new();
    let _hook_id = rt.install_motion();

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(120.0))
            .height(Length::points(48.0));
        tx.edit::<Visual>(n).opacity(0.0);
        tx.edit::<Transform>(n).translate_x(0.0);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::spring(TransitionProperty::All, SpringSpec::new(220.0, 22.0, 1.0)),
        ])));
        tx.commit_into(&mut changes);
        n
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);

    // Warm up override slabs with one full transition cycle.
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node).opacity(1.0);
        tx.edit::<Transform>(node).translate_x(120.0);
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    for frame in 1..=6 {
        let _ = rt.tick_ex(1.0 / 120.0, frame * 8);
        rt.with_scene(|v| {
            let _ = read_prop(v, node, Visual::OPACITY);
        });
    }

    // Measure 60 steady-state 120 Hz active frames across the full C-ABI boundary: MUST be 0 allocs!
    let ((), active_allocs) = count_allocs(|| {
        for frame in 7..=66 {
            let o = rt.tick_ex(1.0 / 120.0, frame * 8);
            assert_eq!(o.demand, NV_TICK_DEMAND_NEXT_FRAME);
            rt.with_scene(|v| {
                let op = read_prop(v, node, Visual::OPACITY).unwrap();
                assert!(op.is_finite());
            });
        }
    });
    assert_eq!(
        active_allocs, 0,
        "steady-state C-ABI declarative motion tick + publish must allocate 0 times (got {active_allocs})"
    );

    // Let spring settle completely, then assert 0 allocs while idle.
    for frame in 67..=400 {
        let o = rt.tick_ex(1.0 / 60.0, frame * 16);
        if o.demand == NV_TICK_DEMAND_IDLE {
            break;
        }
    }
    let ((), idle_allocs) = count_allocs(|| {
        for frame in 0..30 {
            let o = rt.tick_ex(1.0 / 60.0, 10_000 + frame * 16);
            assert_eq!(o.demand, NV_TICK_DEMAND_IDLE);
            assert_eq!(o.changed, 0);
        }
    });
    assert_eq!(
        idle_allocs, 0,
        "idle C-ABI declarative motion ticks must allocate 0 times (got {idle_allocs})"
    );
}

#[test]
fn c_abi_add_tick_hook_failure_during_scene_busy_never_double_frees_ctx() {
    static DESTROYS: AtomicU32 = AtomicU32::new(0);
    DESTROYS.store(0, Ordering::SeqCst);

    unsafe extern "C" fn dummy_tick(
        _ctx: *mut core::ffi::c_void,
        _dt: f32,
        _now: u64,
        _out: *mut u32,
    ) -> u32 {
        NV_TICK_DEMAND_IDLE
    }
    unsafe extern "C" fn count_destroy(_ctx: *mut core::ffi::c_void) {
        DESTROYS.fetch_add(1, Ordering::SeqCst);
    }

    let rt = CAbiRuntime::new();
    let vtable = NvTickHookVtable {
        tick: Some(dummy_tick),
        destroy: Some(count_destroy),
        ..empty_tick_hook_vtable(10)
    };
    // Hold an active scene borrow so `add_tick_hook` fails with `SceneBusy` (Busy).
    rt.with_scene(|_| {
        // SAFETY: `vtable` satisfies `add_tick_hook`'s ABI; callbacks ignore `ctx`.
        let (rc_add, out_id) = unsafe {
            rt.add_raw_tick_hook(&raw const vtable, core::ptr::dangling_mut::<u8>().cast())
        };
        assert_eq!(rc_add, NvRuntimeStatus::Busy.as_i32());
        assert_eq!(out_id, 0);
        // Runtime must NOT call `destroy` on failed `add_tick_hook` — caller keeps ownership.
        assert_eq!(DESTROYS.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn c_abi_removing_animating_hook_restores_base_values_and_marks_node_dirty() {
    let rt = CAbiRuntime::new();
    let hook_id = rt.install_motion();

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
            .height(Length::points(40.0));
        tx.edit::<Visual>(n).opacity(0.0);
        tx.edit::<Transform>(n).translate_x(0.0);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::all(200).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        n
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let _ = rt.tick_ex(1.0 / 60.0, 0);

    // Start animation 0.0 -> 1.0 and advance halfway (opacity ~0.5, tx ~50).
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node).opacity(1.0);
        tx.edit::<Transform>(node).translate_x(100.0);
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let _ = rt.tick_ex(0.1, 100);
    rt.with_scene(|v| {
        assert!((read_prop(v, node, Visual::OPACITY).unwrap() - 0.5).abs() < 1e-2);
        assert!((read_prop(v, node, Transform::TRANSLATE_X).unwrap() - 50.0).abs() < 1.0);
    });

    // Remove the animating hook mid-flight!
    assert_eq!(rt.remove_hook(hook_id), NvRuntimeStatus::Ok.as_i32());

    // Next tick MUST publish base store values (1.0, 100.0) AND mark node dirty in SceneDelta &
    // table dirty_owners so retained hosts never stay frozen mid-animation!
    let o = rt.tick_ex(1.0 / 60.0, 216);
    assert_eq!(o.changed, 1);
    assert_eq!(o.demand, NV_TICK_DEMAND_IDLE);
    rt.with_scene(|v| {
        assert!((read_prop(v, node, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);
        assert!((read_prop(v, node, Transform::TRANSLATE_X).unwrap() - 100.0).abs() < 1e-4);
        assert!(
            scene_dirty_indices(v).contains(&(node.index() as u32)),
            "removed hook must dirty previously overridden node in SceneDelta"
        );
        assert!(
            table_dirty_owners::<Visual>(v).contains(&node),
            "removed hook must dirty Visual table owner"
        );
        assert!(
            table_dirty_owners::<Transform>(v).contains(&node),
            "removed hook must dirty Transform table owner"
        );
    });
}

#[test]
fn c_abi_late_install_extra_demand_schedules_tick_without_demand_callback() {
    static TICKS: AtomicU32 = AtomicU32::new(0);
    TICKS.store(0, Ordering::SeqCst);

    unsafe extern "C" fn seed_on_commit(
        _ctx: *mut core::ffi::c_void,
        _commit: *const NvCommitView,
        _out_next_ms: *mut u32,
    ) -> u32 {
        NV_TICK_DEMAND_NEXT_FRAME
    }
    unsafe extern "C" fn run_tick(
        _ctx: *mut core::ffi::c_void,
        _dt: f32,
        _now: u64,
        _out_next_ms: *mut u32,
    ) -> u32 {
        TICKS.fetch_add(1, Ordering::SeqCst);
        NV_TICK_DEMAND_IDLE
    }

    let rt = CAbiRuntime::new();
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();
    {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);

    let vtable = NvTickHookVtable {
        // Returns Idle from `demand()`; only `on_commit` asks for NextFrame!
        on_commit: Some(seed_on_commit),
        tick: Some(run_tick),
        ..empty_tick_hook_vtable(10)
    };
    // SAFETY: `vtable` satisfies `add_tick_hook`'s ABI; callbacks ignore `ctx`.
    let (rc, _hook_id) = unsafe { rt.add_raw_tick_hook(&raw const vtable, core::ptr::null_mut()) };
    assert_eq!(rc, NvRuntimeStatus::Ok.as_i32());

    let _ = rt.tick_ex(1.0 / 60.0, 16);
    assert_eq!(
        TICKS.load(Ordering::SeqCst),
        1,
        "extra_demand returned by seed on_commit must schedule the hook in FrameTickRegistry"
    );
}

#[test]
fn c_abi_anchor_fill_retarget_glides_across_ffi_and_allocates_zero() {
    let rt = CAbiRuntime::new();
    let _hook_id = rt.install_motion();

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (tab0, tab1, pill) = {
        let mut tx = src.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let t1 = tx.create();
        let pill = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, pill]);
        tx.set_children(bar, &[t0, t1]);
        tx.edit::<Layout>(bar)
            .flex_direction(nativeview_abi::FlexDirection::Row)
            .width(Length::points(300.0))
            .height(Length::points(40.0));
        tx.edit::<Layout>(t0).width(Length::points(80.0)).height(Length::points(36.0));
        tx.edit::<Responsive>(t0).anchor_name("c0");
        tx.edit::<Layout>(t1).width(Length::points(140.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t1).anchor_name("c1");
        tx.edit::<Layout>(pill).position(Position::Absolute);
        tx.edit::<Responsive>(pill)
            .anchor_target("c0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Motion>(pill)
            .transitions(Some(&Transitions::geometry_spring(SpringSpec::snappy())));
        tx.commit_into(&mut changes);
        (t0, t1, pill)
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    assert_eq!(rt.tick_ex(1.0 / 60.0, 0).demand, NV_TICK_DEMAND_IDLE);
    let (r0, r1) = rt.with_scene(|v| (scene_rect(v, tab0).unwrap(), scene_rect(v, tab1).unwrap()));

    // Retarget across C-ABI wire submit: commit frame holds `r0` (no 1-frame flash).
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("c1");
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let r_commit = rt.with_scene(|v| scene_rect(v, pill).unwrap());
    assert!((r_commit.x - r0.x).abs() < 1e-3 && (r_commit.width - r0.width).abs() < 1e-3);

    // Warm 2 ticks, then prove 0 allocations across C-ABI steady-state ticks (with positive probe).
    assert_eq!(rt.tick_ex(1.0 / 60.0, 16).demand, NV_TICK_DEMAND_NEXT_FRAME);
    assert_eq!(rt.tick_ex(1.0 / 60.0, 32).demand, NV_TICK_DEMAND_NEXT_FRAME);
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc positive control probe must observe allocations");
    let (saw_glide, allocs) = count_allocs(|| {
        let mut saw = false;
        for i in 1u64..=15 {
            let o = rt.tick_ex(1.0 / 60.0, 32 + i * 16);
            rt.with_scene(|v| {
                let r = scene_rect(v, pill).unwrap();
                if r.x > 5.0 && r.x < r1.x && scene_moved_indices(v).contains(&(pill.index() as u32)) {
                    saw = true;
                }
            });
            if o.demand == NV_TICK_DEMAND_IDLE {
                break;
            }
        }
        saw
    });
    assert!(saw_glide, "C-ABI anchor glide must interpolate published rects and moved_indices");
    assert_eq!(allocs, 0, "C-ABI anchor glide steady-state ticks must perform 0 allocations");

    let mut settled = false;
    for i in 1u64..=240 {
        if rt.tick_ex(1.0 / 60.0, 300 + i * 16).demand == NV_TICK_DEMAND_IDLE { settled = true; break; }
    }
    assert!(settled);
    let r_end = rt.with_scene(|v| scene_rect(v, pill).unwrap());
    assert!((r_end.x - r1.x).abs() < 1e-3 && (r_end.width - r1.width).abs() < 1e-3);
}
