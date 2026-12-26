//! Playback speed (`time_scale`) tests across [`MotionValues`], [`MotionValueArena`],
//! [`DeclarativeMotionTickHook`], [`DeclarativeMotionHandle`], [`install_tick_hooks`],
//! [`MotionClock`], compositor offload handoff, and zero-allocation steady-state frames.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use nativeview_abi::{
    FlexDirection, FrameId, NodeId, SurfaceId, ValidatedEvents, NV_COMP_ANIM_CAP_ALL,
};
use nativeview_engine::{FrameTickHook, NvApp, TickHookRegistrar, Viewport};
use nativeview_motion::value::{
    with_spring, with_timing, MotionChannel, MotionValueArena, MotionValueId, MotionValueObserver,
};
use nativeview_motion::{
    install_tick_hooks, is_exit_pending, on_exit_settled, write_animations, write_layout_projection,
    write_presence_motion, AnimationSpec, DeclarativeMotionHandle, DeclarativeMotionTickHook,
    EasingCurve, ExitToken, LayoutAnimMode, LayoutProjection, Motion, MotionClock, MotionPose,
    MotionPreference, MotionRuntimeTickHook, MotionValues, PresenceMotion, SpringSpec,
    TransitionProperty, TransitionSpec, Transitions, MAX_TIME_SCALE, MIN_TIME_SCALE,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable, Prop, Transaction};
use nativeview_tables::tables::{Layout, Transform, Visual};
use nativeview_test_support::count_allocs;
use nv_runtime::app::NvAppAdapter;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime, TickDemand, TickPriority};

use crate::common::{make_runtime, read_prop, scene_rect, submit_delta};

#[test]
fn time_scale_clamps_finite_positive_and_ignores_invalid_values() {
    let values = MotionValues::new();
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let mut clock = MotionClock::new();

    assert_eq!(values.time_scale(), 1.0);
    assert_eq!(hook.time_scale(), 1.0);
    assert_eq!(handle.time_scale(), 1.0);
    assert_eq!(clock.time_scale(), 1.0);

    // Lower clamp (0.05) and upper clamp (8.0).
    for &(input, expected) in &[
        (0.25, 0.25),
        (0.001, MIN_TIME_SCALE),
        (f32::MIN_POSITIVE, MIN_TIME_SCALE),
        (100.0, MAX_TIME_SCALE),
        (f32::MAX, MAX_TIME_SCALE),
        (MIN_TIME_SCALE, MIN_TIME_SCALE),
        (MAX_TIME_SCALE, MAX_TIME_SCALE),
        (0.5, 0.5),
    ] {
        values.set_time_scale(input);
        handle.set_time_scale(input);
        clock.set_time_scale(input);
        assert_eq!(values.time_scale(), expected, "MotionValues({input})");
        assert_eq!(hook.time_scale(), expected, "DeclarativeMotionTickHook({input})");
        assert_eq!(handle.time_scale(), expected, "DeclarativeMotionHandle({input})");
        assert_eq!(clock.time_scale(), expected, "MotionClock({input})");
    }

    // Non-finite and non-positive inputs are ignored, preserving the current scale (0.5).
    for invalid in [0.0, -0.0, -0.5, -10.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        values.set_time_scale(invalid);
        handle.set_time_scale(invalid);
        clock.set_time_scale(invalid);
        assert_eq!(values.time_scale(), 0.5, "MotionValues must ignore {invalid}");
        assert_eq!(hook.time_scale(), 0.5, "DeclarativeMotionTickHook must ignore {invalid}");
        assert_eq!(handle.time_scale(), 0.5, "DeclarativeMotionHandle must ignore {invalid}");
        assert_eq!(clock.time_scale(), 0.5, "MotionClock must ignore {invalid}");
    }
}

#[test]
fn motion_values_timed_spring_and_follower_scale_by_quarter_speed_and_snap_when_reduced() {
    let slow = MotionValues::new();
    let normal = MotionValues::new();
    slow.set_time_scale(0.25);

    let timed_slow = slow.create(0.0);
    let timed_norm = normal.create(0.0);
    timed_slow.animate(with_timing(100.0, 400, EasingCurve::Linear));
    timed_norm.animate(with_timing(100.0, 400, EasingCurve::Linear));

    let spring_slow = slow.create(0.0);
    let spring_norm = normal.create(0.0);
    spring_slow.animate(with_spring(100.0, SpringSpec::snappy()));
    spring_norm.animate(with_spring(100.0, SpringSpec::snappy()));

    let src_slow = slow.create(0.0);
    let src_norm = normal.create(0.0);
    let follow_slow = slow.spring(src_slow, SpringSpec::bouncy());
    let follow_norm = normal.spring(src_norm, SpringSpec::bouncy());
    src_slow.set(80.0);
    src_norm.set(80.0);

    // 4 ticks of 25ms at 0.25x == 1 tick of 25ms at 1.0x.
    for _ in 0..4 {
        assert!(slow.tick(0.025));
    }
    assert!(normal.tick(0.025));

    assert!(
        (timed_slow.get() - timed_norm.get()).abs() < 1e-4,
        "timed 4x slower: slow={} norm={}",
        timed_slow.get(),
        timed_norm.get()
    );
    assert!(
        (timed_slow.get() - 6.25).abs() < 1e-3,
        "25ms / 400ms * 100 = 6.25, got {}",
        timed_slow.get()
    );
    assert!(
        (spring_slow.get() - spring_norm.get()).abs() < 1e-3,
        "spring 4x slower: slow={} norm={}",
        spring_slow.get(),
        spring_norm.get()
    );
    assert!(
        (spring_slow.velocity() - spring_norm.velocity()).abs() < 1e-2,
        "spring velocity parity: slow={} norm={}",
        spring_slow.velocity(),
        spring_norm.velocity()
    );
    assert!(
        (follow_slow.get() - follow_norm.get()).abs() < 1e-3,
        "spring follower 4x slower: slow={} norm={}",
        follow_slow.get(),
        follow_norm.get()
    );

    // Mid-flight speed-up to 2.0x settles remaining 375ms of timed_slow in 187.5ms wall time.
    slow.set_time_scale(2.0);
    assert!(slow.tick(0.1)); // +200ms anim -> 225ms / 400ms = 56.25
    assert!((timed_slow.get() - 56.25).abs() < 1e-3, "got {}", timed_slow.get());
    slow.tick(0.1); // +200ms anim -> 425ms >= 400ms -> settled at 100.0
    assert_eq!(timed_slow.get(), 100.0);

    // Under MotionPreference::Reduce at 0.25x, animations still snap immediately.
    let reduced = MotionValues::new();
    reduced.set_time_scale(0.25);
    reduced.set_preference(MotionPreference::Reduce);
    let r_spring = reduced.create(0.0);
    let r_timed = reduced.create(0.0);
    r_spring.animate(with_spring(100.0, SpringSpec::gentle()));
    r_timed.animate(with_timing(50.0, 500, EasingCurve::Linear));
    assert_eq!(r_spring.get(), 100.0);
    assert_eq!(r_timed.get(), 50.0);
    assert!(!reduced.tick(1.0 / 120.0));

    // Mid-flight switch to Reduce at 0.25x also snaps immediately.
    reduced.set_preference(MotionPreference::Full);
    r_timed.animate(with_timing(200.0, 1000, EasingCurve::Linear));
    assert!(reduced.tick(0.04)); // 10ms anim
    assert!(r_timed.get() > 50.0 && r_timed.get() < 60.0);
    reduced.set_preference(MotionPreference::Reduce);
    assert!(!reduced.tick(1.0 / 120.0));
    assert_eq!(r_timed.get(), 200.0);
}

#[test]
fn motion_value_observer_receives_time_scale_changes_only_when_value_changes() {
    struct ScaleSpy(Arc<Mutex<Vec<f32>>>);
    impl MotionValueObserver for ScaleSpy {
        fn trajectory_changed(&mut self, _arena: &MotionValueArena, _id: MotionValueId) {}
        fn binding_changed(&mut self, _arena: &MotionValueArena, _node: NodeId, _ch: MotionChannel, _b: bool) {}
        fn time_scale_changed(&mut self, _arena: &MotionValueArena, time_scale: f32) {
            self.0.lock().unwrap().push(time_scale);
        }
    }

    let log = Arc::new(Mutex::new(Vec::new()));
    let values = MotionValues::new();
    values.with_arena(|a| a.set_observer(Box::new(ScaleSpy(Arc::clone(&log)))));

    values.set_time_scale(1.0); // unchanged
    values.set_time_scale(f32::NAN); // invalid
    values.set_time_scale(0.25);
    values.set_time_scale(0.25); // unchanged
    values.set_time_scale(20.0); // clamped to 8.0
    assert_eq!(*log.lock().unwrap(), [0.25, 8.0]);
}

#[test]
fn declarative_transitions_keyframes_and_projection_scale_and_settle_on_mid_flight_change() {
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

    let (col, rows, fade_node, spin_node) = {
        let mut tx = src.tx();
        let col = tx.create();
        tx.edit::<Layout>(col)
            .width(Length::points(200.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        let rows: Vec<NodeId> = (0..3)
            .map(|_| {
                let r = tx.create();
                tx.edit::<Layout>(r)
                    .width(Length::points(200.0))
                    .height(Length::points(40.0))
                    .flex_shrink(0.0);
                write_layout_projection(&mut tx, r, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
                r
            })
            .collect();
        let fade = tx.create();
        tx.edit::<Layout>(fade).width(Length::points(60.0)).height(Length::points(20.0));
        tx.edit::<Visual>(fade).opacity(0.0);
        tx.edit::<Motion>(fade).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
        ])));
        let spin = tx.create();
        tx.edit::<Layout>(spin).width(Length::points(20.0)).height(Length::points(20.0));
        write_animations(&mut tx, spin, &[AnimationSpec::spin()]);
        tx.set_children(col, &rows);
        tx.set_children(NodeId::ROOT, &[col, fade, spin]);
        tx.commit_into(&mut changes);
        (col, rows, fade, spin)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("seed");

    // Set 0.25x slow-motion before triggering a transition + FLIP layout move.
    handle.set_time_scale(0.25);
    assert_eq!(handle.time_scale(), 0.25);

    let before_y = {
        let g = rt.acquire_scene().expect("scene");
        scene_rect(g.view(), rows[2]).expect("row rect").y
    };
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(fade_node).opacity(1.0);
        tx.set_children(col, &rows[1..]);
        tx.remove(rows[0]);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Advance 200ms wall time (4 x 50ms frames, below SurfaceRuntime's 100ms dt clamp)
    // -> 50ms animation time (exact 25% of 200ms fade!).
    let mut now = 0u64;
    let mut o1 = rt.tick_ex(0.05, { now += 50; now }).expect("slow tick 1");
    for _ in 0..3 {
        now += 50;
        o1 = rt.tick_ex(0.05, now).expect("slow tick");
    }
    assert_eq!(o1.demand, TickDemand::NextFrame);
    let (op_slow, rot_slow, ty_slow) = {
        let g = rt.acquire_scene().expect("scene");
        let v = g.view();
        assert!((scene_rect(v, rows[2]).unwrap().y - (before_y - 40.0)).abs() < 1e-3);
        (
            read_prop(v, fade_node, Visual::OPACITY).unwrap(),
            read_prop(v, spin_node, Transform::ROTATE_DEG).unwrap(),
            read_prop(v, rows[2], Transform::TRANSLATE_Y).unwrap_or(0.0),
        )
    };
    assert!((op_slow - 0.25).abs() < 1e-3, "expected 0.25 at 200ms * 0.25x, got {op_slow}");
    // Spin started at seed tick (16.67ms at 1x -> 6 deg) + 50ms at 0.25x -> ~24 deg (far below 78 deg).
    assert!(rot_slow < 35.0, "keyframes must also scale with time_scale, got {rot_slow}");
    assert!(ty_slow > 15.0 && ty_slow < 40.0, "projection flight must slow down, got {ty_slow}");

    // Change time_scale mid-flight to 2.0x: remaining 150ms of fade settles in 75ms wall time!
    handle.set_time_scale(2.0);
    now += 50;
    let _ = rt.tick_ex(0.05, now).expect("mid-flight speedup"); // +100ms anim -> 150ms / 200ms = 0.75
    {
        let g = rt.acquire_scene().expect("scene");
        let op = read_prop(g.view(), fade_node, Visual::OPACITY).unwrap();
        assert!((op - 0.75).abs() < 1e-3, "expected 0.75 after +100ms scaled, got {op}");
    }
    now += 25;
    let _ = rt.tick_ex(0.025, now).expect("fade finish"); // +50ms anim -> 200ms -> settled at 1.0
    {
        let g = rt.acquire_scene().expect("scene");
        assert!((read_prop(g.view(), fade_node, Visual::OPACITY).unwrap() - 1.0).abs() < 1e-4);
    }

    // Projection flight settles cleanly to translate_y == 0.0.
    for _ in 0..60 {
        now += 16;
        let _ = rt.tick_ex(0.016, now).expect("settle projection");
    }
    {
        let g = rt.acquire_scene().expect("scene");
        let ty = read_prop(g.view(), rows[2], Transform::TRANSLATE_Y).unwrap_or(0.0);
        assert!(ty.abs() < 1e-3, "projection flight must settle cleanly, got {ty}");
    }

    // Reduced motion snaps transitions even when time_scale = 0.25.
    handle.set_time_scale(0.25);
    handle.set_reduced_motion(true);
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(fade_node).opacity(0.0);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(0.016, now + 16).expect("reduced tick");
    {
        let g = rt.acquire_scene().expect("scene");
        assert!((read_prop(g.view(), fade_node, Visual::OPACITY).unwrap() - 0.0).abs() < 1e-4);
    }
}

/// Unified `install_tick_hooks` fixture (exact production C-ABI `AppTickHook` path): setting
/// `values.set_time_scale(0.25)` scales BOTH `MotionValue` animations AND declarative transitions,
/// `Presence` exits, and `ProjectionEngine` flights on the same surface with 0 allocations.
#[test]
fn install_tick_hooks_shares_time_scale_across_motion_values_and_declarative_with_zero_alloc() {
    nativeview_tables::tables::register_core_tables();
    let _ = Motion::slot();

    #[derive(Default)]
    struct Scene {
        store: NodeStore,
        changes: ChangeSet,
    }
    #[derive(Clone)]
    struct Shared {
        scene: Arc<Mutex<Scene>>,
        values: MotionValues,
        handle: Arc<Mutex<Option<DeclarativeMotionHandle>>>,
    }
    struct App {
        shared: Shared,
        enc: WireEncoder,
        out: Vec<u8>,
    }
    impl NvApp for App {
        fn create(_: SurfaceId) -> Self { unreachable!() }
        fn render(&mut self, _: FrameId) -> &[u8] {
            let mut s = self.shared.scene.lock().unwrap_or_else(PoisonError::into_inner);
            self.out.clear();
            if !s.changes.created.is_empty() || !s.changes.touched.is_empty() || !s.changes.removed.is_empty() {
                let Scene { store, changes } = &mut *s;
                self.enc.encode(store, changes, &mut self.out);
                *changes = ChangeSet::default();
            }
            &self.out
        }
        fn dispatch_events(&mut self, _: ValidatedEvents<'_>) -> bool { false }
        fn poll_work(&mut self, _: &core::task::Waker) -> bool {
            let s = self.shared.scene.lock().unwrap_or_else(PoisonError::into_inner);
            !s.changes.created.is_empty() || !s.changes.touched.is_empty() || !s.changes.removed.is_empty()
        }
        fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
            let h = install_tick_hooks(hooks, self.shared.values).expect("install hooks");
            *self.shared.handle.lock().unwrap_or_else(PoisonError::into_inner) = Some(h);
        }
    }

    let values = MotionValues::new();
    let shared = Shared { scene: Arc::default(), values, handle: Arc::default() };
    let mut rt = RuntimeBuilder::new()
        .surface_id(SurfaceId::ROOT)
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(NvAppAdapter::new(App {
            shared: shared.clone(),
            enc: WireEncoder::default(),
            out: Vec::new(),
        })))
        .build();

    let handle = shared.handle.lock().unwrap().clone().expect("handle installed");
    // Bidirectional sync between MotionValues and DeclarativeMotionHandle.
    values.set_time_scale(0.25);
    assert_eq!(handle.time_scale(), 0.25);
    handle.set_time_scale(0.5);
    assert_eq!(values.time_scale(), 0.5);
    values.set_time_scale(0.25);

    let edit = |f: Box<dyn FnOnce(&mut Transaction<'_>) -> NodeId>| {
        let mut s = shared.scene.lock().unwrap();
        let Scene { store, changes } = &mut *s;
        let mut tx = store.tx();
        let id = f(&mut tx);
        tx.commit_into(changes);
        id
    };

    let node = edit(Box::new(|tx| {
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Visual>(n).opacity(0.0);
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
        ])));
        n
    }));
    let mut now = 0u64;
    let mut step = |rt: &mut SurfaceRuntime, dt_ms: u64| {
        now += dt_ms;
        rt.tick_ex(dt_ms as f32 / 1000.0, now).expect("tick").demand
    };
    let _ = step(&mut rt, 16);

    // Start both a MotionValue timing AND a declarative opacity transition (both 200ms linear).
    let mv_x = values.create(0.0);
    values.bind(node, MotionChannel::TranslateX, mv_x);
    mv_x.animate(with_timing(100.0, 200, EasingCurve::Linear));
    edit(Box::new(move |tx| {
        tx.edit::<Visual>(node).opacity(1.0);
        node
    }));
    // Frame 1: renders commit (opacity transition starts at 0.0; mv_x advances 16ms * 0.25 = 4ms).
    assert_eq!(step(&mut rt, 16), TickDemand::NextFrame);

    // Step 10 frames of 20ms (200ms wall time -> 50ms anim time = 25% progress on opacity, ~27% on mv_x).
    for _ in 0..10 {
        assert_eq!(step(&mut rt, 20), TickDemand::NextFrame);
    }
    let read = |rt: &SurfaceRuntime, prop: Prop<Visual, f32>| {
        read_prop(rt.acquire_scene().unwrap().view(), node, prop).unwrap()
    };
    let op = read(&rt, Visual::OPACITY);
    let tx_val = read_prop(rt.acquire_scene().unwrap().view(), node, Transform::TRANSLATE_X).unwrap();
    assert!((op - 0.25).abs() < 0.02, "declarative opacity at 0.25x: {op}");
    assert!((tx_val - 27.0).abs() < 1.0, "motion value translate_x at 0.25x: {tx_val}");

    // Steady-state 0-alloc proof at time_scale = 0.25 AND mid-flight time_scale change!
    let (_, allocs) = count_allocs(|| {
        for i in 0..8 {
            if i == 4 {
                values.set_time_scale(0.5);
            }
            assert_eq!(step(&mut rt, 10), TickDemand::NextFrame);
        }
    });
    assert_eq!(allocs, 0, "slow-mo ticks and mid-flight time_scale updates must allocate nothing");

    // Settle both cleanly.
    while step(&mut rt, 20) != TickDemand::Idle {}
    assert_eq!(read(&rt, Visual::OPACITY), 1.0);
    assert_eq!(read_prop(rt.acquire_scene().unwrap().view(), node, Transform::TRANSLATE_X).unwrap(), 100.0);

    // Presence exit also scales 4x slower at 0.25x!
    values.set_time_scale(0.25);
    let token = ExitToken::next();
    let settled = Arc::new(AtomicU32::new(0));
    let s = Arc::clone(&settled);
    on_exit_settled(token, move || {
        s.fetch_add(1, Ordering::SeqCst);
    });
    edit(Box::new(move |tx| {
        let exit = (MotionPose::new().opacity(0.0), TransitionSpec::all(100).easing(EasingCurve::Linear));
        write_presence_motion(
            tx,
            node,
            PresenceMotion { exit: Some(exit), exiting: Some(token), ..PresenceMotion::default() },
        );
        node
    }));
    let _ = step(&mut rt, 16); // commit starts exit
    for _ in 0..4 {
        let _ = step(&mut rt, 50); // 200ms wall = 50ms anim -> halfway through 100ms exit!
    }
    assert!(is_exit_pending(token), "exit must still be running at 200ms wall under 0.25x");
    for _ in 0..5 {
        let _ = step(&mut rt, 50); // +250ms wall = +62.5ms anim -> 112.5ms >= 100ms -> settled!
    }
    assert!(!is_exit_pending(token), "exit settles once scaled duration elapses");
    assert_eq!(settled.load(Ordering::SeqCst), 1);

    // Detaching the app unbinds the declarative time_scale waker cleanly.
    let wakes = Arc::new(AtomicU32::new(0));
    let w = Arc::clone(&wakes);
    rt.wake_bridge().set_sink(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    rt.detach_app().expect("detach");
    let before = wakes.load(Ordering::SeqCst);
    values.set_time_scale(1.0);
    assert_eq!(wakes.load(Ordering::SeqCst), before, "detached hook waker must never fire");
}

#[test]
fn compositor_offload_hands_off_to_cpu_when_time_scale_leaves_unity() {
    let values = MotionValues::new();
    let mut rt = make_runtime();
    rt.set_compositor_anim_caps(NV_COMP_ANIM_CAP_ALL).expect("set caps");
    let hook = DeclarativeMotionTickHook::with_motion_values(values);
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
        tx.edit::<Layout>(n).width(Length::points(80.0)).height(Length::points(80.0));
        write_animations(&mut tx, n, &[AnimationSpec::spin()]);
        tx.commit_into(&mut changes);
        n
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // At 1.0x, infinite @keyframes offloads to host compositor and sleeps at Idle.
    let o0 = rt.tick_ex(0.016, 16).expect("tick 1x");
    assert_eq!(o0.demand, TickDemand::Idle);
    assert_eq!(rt.acquire_scene().unwrap().view().compositor_animation_count, 1);

    // Switching to 0.25x disables offload, wakes to NextFrame, and drives rotation on CPU at 0.25x.
    values.set_time_scale(0.25);
    let o1 = rt.tick_ex(0.02, 36).expect("tick slow-mo handoff");
    assert_eq!(o1.demand, TickDemand::NextFrame);
    assert_eq!(rt.acquire_scene().unwrap().view().compositor_animation_count, 0);
    let rot_a = read_prop(rt.acquire_scene().unwrap().view(), node, Transform::ROTATE_DEG).unwrap();
    let o2 = rt.tick_ex(0.1, 136).expect("tick slow-mo advance");
    assert_eq!(o2.demand, TickDemand::NextFrame);
    let rot_b = read_prop(rt.acquire_scene().unwrap().view(), node, Transform::ROTATE_DEG).unwrap();
    // 100ms wall at 0.25x = 25ms anim = 9 deg of a 1000ms 360-deg spin!
    assert!(((rot_b - rot_a) - 9.0).abs() < 0.5, "expected +9 deg at 0.25x, got {} -> {}", rot_a, rot_b);

    // Returning to 1.0x re-enables host compositor offload and sleeps at Idle again.
    values.set_time_scale(1.0);
    let o3 = rt.tick_ex(0.016, 152).expect("tick back to 1x");
    assert_eq!(o3.demand, TickDemand::Idle);
    assert_eq!(rt.acquire_scene().unwrap().view().compositor_animation_count, 1);
}

#[test]
fn motion_runtime_tick_hook_respects_clock_time_scale_and_pause() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Visual>(n).opacity(0.0);
        tx.commit_into(&mut ChangeSet::default());
        n
    };
    let mut hook = MotionRuntimeTickHook::new();
    let clock = hook.clock();
    {
        let mut c = clock.lock().unwrap();
        c.set_time_scale(0.25);
        c.animate_transition(
            (node, TransitionProperty::Opacity),
            TransitionSpec::new(TransitionProperty::Opacity, 200).easing(EasingCurve::Linear),
            0.0,
            1.0,
        );
    }
    {
        let mut tx = store.tx();
        assert_eq!(hook.tick(&mut tx, 0.2, 200), TickDemand::NextFrame);
        tx.commit_into(&mut ChangeSet::default());
    }
    assert!((store.row::<Visual>(node).opacity() - 0.25).abs() < 1e-3);

    clock.lock().unwrap().set_paused(true);
    {
        let mut tx = store.tx();
        assert_eq!(hook.tick(&mut tx, 0.5, 700), TickDemand::Idle);
        tx.commit_into(&mut ChangeSet::default());
    }
    assert!((store.row::<Visual>(node).opacity() - 0.25).abs() < 1e-3);
}
