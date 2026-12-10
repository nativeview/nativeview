//! `MotionValueTickHook` on a real `SurfaceRuntime`: published `NvSceneView` values, off-tick
//! wakes, idle demand, zero `NodeStore` commits, zero component re-renders, and `CountingAlloc`
//! proofs for 120 Hz active and idle frames.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, NodeId, SurfaceId};
use nativeview_motion::value::{
    use_derived_color, use_motion_value, with_repeat, with_sequence, with_spring, with_timing,
    ColorMapping, Extrapolation, MotionChannel, Repeat, ScalarMapping,
};
use nativeview_motion::{
    DeclarativeMotionTickHook, EasingCurve, Motion, MotionValueTickHook, MotionValues, NodeMotionExt,
    SpringSpec, TransitionSpec, Transitions,
};
use nv_runtime::{TickDemand, TickPriority};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Transform, Visual};
use nativeview_test_support::count_allocs;
use nativeview_reactive::{current_scope_id, dispose_scope, Signal};
use nativeview_view::{Node, ReactiveSurface, Show};

use crate::common::{make_runtime, read_prop, submit_delta};

#[test]
fn bound_values_reach_the_published_scene_and_idle_when_settled() {
    let mut rt = make_runtime();
    let values = MotionValues::new();
    let wakes = Arc::new(AtomicU32::new(0));
    let w = Arc::clone(&wakes);
    rt.set_wake_callback(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    }));
    let _ = rt
        .add_tick_hook_with_priority(MotionValueTickHook::PRIORITY, Box::new(MotionValueTickHook::new(values)))
        .expect("add hook");

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(80.0)).height(Length::points(40.0));
        tx.edit::<Visual>(n).opacity(1.0).background(Rgba::rgb(10, 10, 10));
        tx.edit::<Transform>(n).translate_x(5.0).translate_y(7.0);
        tx.commit_into(&mut changes);
        n
    };
    submit_delta(&src, &changes, &mut WireEncoder::default(), &mut Vec::new(), &mut rt);
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("seed");

    let x = values.create(0.0);
    let fade = values.derived(x, ScalarMapping::interpolate(&[0.0, 100.0], &[1.0, 0.25], Extrapolation::Clamp));
    let bg = values.derived_color(
        x,
        ColorMapping::interpolate(&[0.0, 100.0], &[ColorRgba::rgb(0, 0, 0), ColorRgba::rgb(200, 100, 0)], Extrapolation::Clamp),
    );
    values.bind(node, MotionChannel::TranslateX, x);
    values.bind(node, MotionChannel::Opacity, fade);
    values.bind(node, MotionChannel::Background, bg);
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("publish bindings");
    let wakes_before = wakes.load(Ordering::Relaxed);
    x.animate(with_timing(100.0, 200, EasingCurve::Linear));
    assert!(wakes.load(Ordering::Relaxed) > wakes_before, "animate wakes the idle runtime");
    // The runtime is scheduled now: reads and further changes before its frame never wake it.
    let scheduled = wakes.load(Ordering::Relaxed);
    for _ in 0..8 {
        let _ = (x.get(), x.velocity(), x.is_animating(), bg.get());
    }
    x.animate(with_timing(100.0, 200, EasingCurve::Linear));
    assert_eq!(wakes.load(Ordering::Relaxed), scheduled, "no wake per read or while a frame is pending");

    let o = rt.tick_ex(0.1, 100).expect("mid");
    assert!(o.changed);
    assert_eq!(o.demand, TickDemand::NextFrame);
    {
        let guard = rt.acquire_scene().expect("scene");
        let v = guard.view();
        assert!((read_prop(v, node, Transform::TRANSLATE_X).unwrap() - 50.0).abs() < 1e-3);
        assert_eq!(read_prop(v, node, Transform::TRANSLATE_Y).unwrap(), 7.0, "unbound channels keep authored values");
        assert!((read_prop(v, node, Visual::OPACITY).unwrap() - 0.625).abs() < 1e-4);
        assert_eq!(read_prop(v, node, Visual::BACKGROUND).unwrap(), Rgba::rgb(100, 50, 0));
    }
    let mut idle = false;
    for i in 0..60u64 {
        if rt.tick_ex(1.0 / 60.0, 200 + i * 16).expect("settle").demand == TickDemand::Idle {
            idle = true;
            break;
        }
    }
    assert!(idle, "the runtime idles once every value settled");
    {
        let guard = rt.acquire_scene().expect("scene");
        assert_eq!(read_prop(guard.view(), node, Transform::TRANSLATE_X).unwrap(), 100.0);
    }

    // A synchronous `set` (e.g. from a drag) republishes on the next tick.
    x.set(-20.0);
    let o = rt.tick_ex(1.0 / 60.0, 2000).expect("set");
    assert!(o.changed);
    {
        let guard = rt.acquire_scene().expect("scene");
        assert_eq!(read_prop(guard.view(), node, Transform::TRANSLATE_X).unwrap(), -20.0);
    }

    // Unbinding restores the authored values.
    values.unbind(node, MotionChannel::TranslateX);
    let _ = rt.tick_ex(1.0 / 60.0, 2100).expect("unbind");
    let guard = rt.acquire_scene().expect("scene");
    assert_eq!(read_prop(guard.view(), node, Transform::TRANSLATE_X).unwrap(), 5.0);
}

#[test]
fn hundred_plus_values_at_120hz_allocate_nothing() {
    let (_, probe) = count_allocs(|| std::hint::black_box(Vec::<u8>::with_capacity(8)));
    assert!(probe >= 1, "CountingAlloc observes allocations");

    let mut rt = make_runtime();
    let values = MotionValues::new();
    let _ = rt
        .add_tick_hook_with_priority(MotionValueTickHook::PRIORITY, Box::new(MotionValueTickHook::new(values)))
        .expect("add hook");

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let nodes: Vec<NodeId> = {
        let mut tx = src.tx();
        let nodes: Vec<NodeId> = (0..64).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &nodes);
        for &n in &nodes {
            tx.edit::<Layout>(n).width(Length::points(10.0)).height(Length::points(10.0));
        }
        tx.commit_into(&mut changes);
        nodes
    };
    submit_delta(&src, &changes, &mut WireEncoder::default(), &mut Vec::new(), &mut rt);

    let mut sources = Vec::new();
    for (i, &n) in nodes.iter().enumerate() {
        let x = values.create(0.0);
        let follower = values.spring(x, SpringSpec::gentle());
        let scale = values.derived(follower, ScalarMapping::interpolate(&[0.0, 50.0, 100.0], &[1.0, 1.2, 1.0], Extrapolation::Extend));
        let bg = values.derived_color(
            x,
            ColorMapping::interpolate(&[0.0, 100.0], &[ColorRgba::BLACK, ColorRgba::WHITE], Extrapolation::Clamp),
        );
        values.bind(n, MotionChannel::TranslateX, follower);
        values.bind(n, MotionChannel::ScaleX, scale);
        values.bind(n, MotionChannel::Background, bg);
        let anim = match i % 3 {
            0 => with_repeat(with_timing(100.0, 400, EasingCurve::EaseInOut), Repeat::Infinite, true),
            1 => with_repeat(
                with_sequence([with_spring(100.0, SpringSpec::bouncy()), with_timing(0.0, 300, EasingCurve::Ease)]),
                Repeat::Infinite,
                false,
            ),
            _ => with_repeat(with_spring(100.0, SpringSpec::stiff()).with_velocity(500.0), Repeat::Infinite, true),
        };
        x.animate(anim);
        sources.push(x);
    }

    for step in 0u64..4 {
        let _ = rt.tick_ex(1.0 / 120.0, step * 8).expect("warm");
    }
    let (published, active_allocs) = count_allocs(|| {
        let mut published = 0;
        for step in 0u64..120 {
            let o = rt.tick_ex(1.0 / 120.0, 40 + step * 8).expect("active");
            published += usize::from(o.changed);
            // App-side reads and retargets are allocation-free too.
            std::hint::black_box(sources[(step % 64) as usize].get());
        }
        published
    });
    assert_eq!(published, 120, "every frame republishes");
    assert_eq!(active_allocs, 0, "steady-state 120 Hz motion value frames must not allocate");

    for x in &sources {
        x.cancel();
    }
    for step in 0u64..2000 {
        if rt.tick_ex(1.0 / 120.0, 2000 + step * 8).expect("settle").demand == TickDemand::Idle {
            break;
        }
    }
    let (_, idle_allocs) = count_allocs(|| {
        for step in 0u64..60 {
            let o = rt.tick_ex(1.0 / 120.0, 40_000 + step * 8).expect("idle");
            assert_eq!(o.demand, TickDemand::Idle);
        }
    });
    assert_eq!(idle_allocs, 0, "idle frames must not allocate");
}

#[test]
fn view_bindings_animate_without_rerendering_or_committing() {
    let renders = Rc::new(Cell::new(0u32));
    let captured = Rc::new(Cell::new(None));
    let values = MotionValues::new();
    let (r, c) = (Rc::clone(&renders), Rc::clone(&captured));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        nativeview_motion::value::provide_motion_values(values);
        r.set(r.get() + 1);
        let x = use_motion_value(0.0);
        let tint = use_derived_color(
            x,
            ColorMapping::interpolate(&[0.0, 1.0], &[ColorRgba::BLACK, ColorRgba::WHITE], Extrapolation::Clamp),
        );
        c.set(Some(x));
        Node::new().motion_x(x).motion_scale(x).motion_bg(tint)
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    let x = captured.get().expect("value");
    let bound: Vec<MotionChannel> = values.with_arena_ref(|a| a.bindings_of(node).iter().map(|b| b.channel).collect());
    assert_eq!(bound, [MotionChannel::TranslateX, MotionChannel::ScaleX, MotionChannel::ScaleY, MotionChannel::Background]);

    x.animate(with_spring(1.0, SpringSpec::snappy()));
    while values.tick(1.0 / 120.0) {}
    let reconcile = surface.reconcile(FrameId(2));
    std::hint::black_box(reconcile);
    assert_eq!(renders.get(), 1, "animating a motion value never re-renders the component");
    assert!(surface.store().try_row::<Transform>(node).is_none(), "nothing is committed to NodeStore");
    assert_eq!(x.get(), 1.0);

    drop(surface);
    assert!(!x.is_live(), "scope disposal releases the value");
    assert!(values.with_arena_ref(|a| a.bindings().is_empty()), "and its bindings");
}

/// Unmounting a bound node unbinds it as its scope disposes, also when the disposal carries
/// no transaction (a host or renderer disposing the scope directly): no frame is needed and
/// no binding (or Web animation) outlives the node.
#[test]
fn unmounting_a_bound_node_drops_its_binding_at_once() {
    for direct in [false, true] {
        let values = MotionValues::new();
        let x = values.create(0.0);
        let (shown, scope) = (Rc::new(Cell::new(None)), Rc::new(Cell::new(None)));
        let (sh, sc) = (Rc::clone(&shown), Rc::clone(&scope));
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let visible = Signal::new(true);
            sh.set(Some(visible));
            let sc = Rc::clone(&sc);
            Node::new().child(Show::new(visible, move || {
                sc.set(Some(current_scope_id()));
                Node::new().child(Node::new().motion_x(x))
            }))
        });
        let _ = surface.reconcile(FrameId(1));
        let parent = surface.store().children(NodeId::ROOT)[0];
        let node = surface.store().children(surface.store().children(parent)[0])[0];
        let bound = |values: MotionValues| values.with_arena_ref(|a| a.bindings_of(node).len());
        assert_eq!(bound(values), 1);
        if direct {
            surface.in_root_scope(|| dispose_scope(scope.get().expect("scope")));
        } else {
            surface.in_root_scope(|| shown.get().expect("mounted").set(false));
            let _ = surface.reconcile(FrameId(2));
            assert!(!surface.store().is_live(node));
        }
        assert_eq!(bound(values), 0, "direct: {direct}: the unmount itself unbinds");
        assert!(x.is_live(), "a value owned outside the scope survives");
    }
}

#[test]
fn bound_channels_override_declarative_transform_transitions_in_any_registration_order() {
    let mut rt = make_runtime();
    let values = MotionValues::new();
    // Registered first, dispatched after the declarative hook (and its whole-transform overrides).
    let _ = rt
        .add_tick_hook_with_priority(MotionValueTickHook::PRIORITY, Box::new(MotionValueTickHook::new(values)))
        .expect("add value hook");
    let declarative = DeclarativeMotionTickHook::new();
    let handle = declarative.handle();
    let (_id, waker) = rt.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(declarative)).expect("add hook");
    handle.bind_waker(waker);

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(40.0)).height(Length::points(40.0));
        tx.edit::<Transform>(n).translate_x(0.0).scale_x(1.0);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([TransitionSpec::all(200).easing(EasingCurve::Linear)])));
        tx.commit_into(&mut changes);
        n
    };
    let (mut enc, mut buf) = (WireEncoder::default(), Vec::new());
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("seed");

    let x = values.create(-30.0);
    values.bind(node, MotionChannel::TranslateX, x);
    let mut changes = ChangeSet::default();
    {
        let mut tx = src.tx();
        tx.edit::<Transform>(node).translate_x(100.0).scale_x(2.0);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("start transition");
    let _ = rt.tick_ex(0.1, 116).expect("mid transition");
    let guard = rt.acquire_scene().expect("scene");
    let v = guard.view();
    assert_eq!(read_prop(v, node, Transform::TRANSLATE_X).unwrap(), -30.0, "the bound channel wins");
    let scale = read_prop(v, node, Transform::SCALE_X).unwrap();
    assert!(scale > 1.0 && scale < 2.0, "unbound channels keep transitioning: {scale}");
}

/// Two surfaces driving one arena: each surface's hook keeps its own waker, so a second surface
/// attaching never steals the first one's wakes and detaching it never silences the first; a
/// `set` on a bound value at rest wakes the idle runtime.
#[test]
fn every_surface_driving_a_shared_arena_keeps_its_wakes() {
    let values = MotionValues::new();
    let counted = |rt: &mut nv_runtime::SurfaceRuntime| {
        let wakes = Arc::new(AtomicU32::new(0));
        let w = Arc::clone(&wakes);
        rt.set_wake_callback(Arc::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        }));
        wakes
    };
    let add = |rt: &mut nv_runtime::SurfaceRuntime| {
        rt.add_tick_hook_with_priority(MotionValueTickHook::PRIORITY, Box::new(MotionValueTickHook::new(values)))
            .expect("add hook")
            .0
    };
    let (mut rt1, mut rt2) = (make_runtime(), make_runtime());
    let (wakes1, wakes2) = (counted(&mut rt1), counted(&mut rt2));
    let _ = add(&mut rt1);
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(80.0)).height(Length::points(40.0));
        tx.edit::<Transform>(n).translate_x(5.0);
        tx.commit_into(&mut changes);
        n
    };
    submit_delta(&src, &changes, &mut WireEncoder::default(), &mut Vec::new(), &mut rt1);
    let mut now = 0u64;
    let mut settle = |rt: &mut nv_runtime::SurfaceRuntime| {
        let settled = (0..200).any(|_| {
            now += 8;
            rt.tick_ex(1.0 / 120.0, now).expect("tick").demand == TickDemand::Idle
        });
        assert!(settled, "never settled");
    };
    settle(&mut rt1);
    let x = values.create(0.0);
    values.bind(node, MotionChannel::TranslateX, x);
    settle(&mut rt1);
    let wakes_of = |v: f32| {
        let before = (wakes1.load(Ordering::Relaxed), wakes2.load(Ordering::Relaxed));
        x.set(v);
        (wakes1.load(Ordering::Relaxed) - before.0, wakes2.load(Ordering::Relaxed) - before.1)
    };

    let id2 = add(&mut rt2);
    let (w1, w2) = wakes_of(10.0);
    assert!(w1 > 0 && w2 > 0, "both surfaces woken while both are attached: {w1} {w2}");
    // Surface 2 never ticks: its hook would prune surface 1's `NodeId`-keyed bindings (arenas
    // are per surface); only the wake fan-out is shared here.
    settle(&mut rt1);
    assert!(rt2.remove_tick_hook(id2).expect("remove"), "surface 2 detaches");
    let (w1, w2) = wakes_of(20.0);
    assert!(w1 > 0, "surface 1 still woken after surface 2 detached");
    assert_eq!(w2, 0, "the detached surface is never woken");
    settle(&mut rt1);
    let translate_x = rt1.acquire_scene().ok().and_then(|g| read_prop(g.view(), node, Transform::TRANSLATE_X));
    assert_eq!(translate_x, Some(20.0));

    let (_, allocs) = count_allocs(|| {
        for i in 0..8 {
            let before = wakes1.load(Ordering::Relaxed);
            x.set(i as f32);
            assert!(wakes1.load(Ordering::Relaxed) > before, "set wakes surface 1");
            settle(&mut rt1);
        }
    });
    assert_eq!(allocs, 0, "binding wakes and the frames they schedule allocate nothing");
}
