//! `MotionValues` arena: derived graph, spring followers, velocities, drag tracking,
//! interruption, completion callbacks, disposal, reduced motion, and publish-time overrides.

mod edge_cases;
mod params;
#[cfg(feature = "view")]
mod runtime;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_engine::{
    FrameTickHook, ScenePublishOverrides, TickDemand, OVERRIDE_BACKGROUND, OVERRIDE_OPACITY,
    OVERRIDE_SCALE_X, OVERRIDE_SCALE_Y, OVERRIDE_TRANSLATE_X,
};
use nativeview_motion::value::{
    with_decay, with_repeat, with_sequence, with_spring, with_timing, ColorMapping, Extrapolation,
    MotionChannel, Repeat, ScalarMapping,
};
use nativeview_motion::{
    DecaySpec, EasingCurve, MotionPreference, MotionValueTickHook, MotionValues, SpringSpec,
};
use nativeview_store::{ChangeSet, NodeStore};

const DT: f32 = 1.0 / 120.0;

fn run_until_idle(values: MotionValues) -> usize {
    (1..=10_000).find(|_| !values.tick(DT)).expect("settles")
}

#[test]
fn derived_values_update_synchronously_on_set() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let scale = values.derived(
        x,
        ScalarMapping::interpolate(&[-100.0, 0.0, 100.0], &[0.5, 1.0, 0.5], Extrapolation::Clamp),
    );
    let doubled = values.derived(scale, ScalarMapping::Affine { scale: 2.0, offset: 0.0 });
    let bg = values.derived_color(
        x,
        ColorMapping::interpolate(&[0.0, 100.0], &[ColorRgba::BLACK, ColorRgba::WHITE], Extrapolation::Clamp),
    );
    assert_eq!((scale.get(), doubled.get(), bg.get()), (1.0, 2.0, ColorRgba::BLACK));
    x.set(50.0);
    assert_eq!((scale.get(), doubled.get()), (0.75, 1.5), "derived chain is topologically up to date");
    assert_eq!(bg.get(), ColorRgba::rgb(128, 128, 128));
    x.set(400.0);
    assert_eq!((scale.get(), bg.get()), (0.5, ColorRgba::WHITE));
    // Frames continue only until the drag velocity of the last `set` decays (100 ms).
    assert!((12..=13).contains(&run_until_idle(values)));
    assert_eq!(x.velocity(), 0.0);
}

#[test]
fn spring_follower_tracks_source_with_physics() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let follower = values.spring(x, SpringSpec::snappy());
    x.set(100.0);
    assert_eq!(follower.get(), 0.0, "follows from the next frame on");
    assert!(follower.is_animating());
    values.tick(DT);
    let first = follower.get();
    assert!(first > 0.0 && first < 100.0);
    // Retarget mid-flight: velocity is preserved, no jump.
    x.set(-50.0);
    let before = (follower.get(), follower.velocity());
    values.tick(DT);
    assert!(follower.get() > before.0, "still moving up on momentum");
    run_until_idle(values);
    assert_eq!((follower.get(), follower.velocity()), (-50.0, 0.0));
    assert!(!follower.is_animating());
}

#[test]
fn velocity_values_follow_animations_and_drags() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let vx = values.velocity_of(x);
    x.animate(with_timing(100.0, 500, EasingCurve::Linear));
    values.tick(0.1);
    assert!((vx.get() - 200.0).abs() < 0.1, "{}", vx.get());
    assert_eq!(vx.get(), x.velocity());

    let drag = values.create(0.0);
    let drag_v = values.velocity_of(drag);
    for i in 1..=6u64 {
        drag.set_at(i as f32 * 10.0, 1000 + i * 16);
    }
    assert!((drag.velocity() - 625.0).abs() < 1.0, "10 px / 16 ms: {}", drag.velocity());
    assert_eq!(drag_v.get(), drag.velocity());
    // Releasing into a decay inherits the tracked velocity.
    drag.animate(with_decay(DecaySpec::apple(), drag.velocity()));
    assert!(drag.is_animating());
    run_until_idle(values);
    assert!(drag.get() > 60.0 && drag.velocity() == 0.0);
}

#[test]
fn interruption_preserves_value_and_velocity() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    x.animate(with_spring(200.0, SpringSpec::gentle()));
    for _ in 0..12 {
        values.tick(DT);
    }
    let (v, vel) = (x.get(), x.velocity());
    assert!(vel > 0.0);
    x.animate(with_spring(0.0, SpringSpec::gentle()));
    assert_eq!((x.get(), x.velocity()), (v, vel), "the new spring starts from the live state");
    values.tick(DT);
    assert!(x.get() > v, "momentum carries it further before turning");
    x.cancel();
    assert_eq!(x.velocity(), 0.0);
    let held = x.get();
    assert!(!values.tick(DT));
    assert_eq!(x.get(), held);
}

#[test]
fn completion_callbacks_report_finished_or_interrupted() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    let log = Arc::new(Mutex::new(Vec::new()));
    let record = |tag: &'static str| {
        let log = Arc::clone(&log);
        move |finished: bool| log.lock().unwrap().push((tag, finished))
    };
    x.animate_with_on_complete(with_timing(1.0, 100, EasingCurve::Linear), record("a"));
    x.animate_with_on_complete(with_timing(2.0, 100, EasingCurve::Linear), record("b"));
    run_until_idle(values);
    x.animate_with_on_complete(with_timing(3.0, 100, EasingCurve::Linear), record("c"));
    x.cancel();
    x.animate_with_on_complete(with_timing(4.0, 100, EasingCurve::Linear), record("d"));
    x.set(9.0);
    x.animate_with_on_complete(with_timing(4.0, 100, EasingCurve::Linear), record("e"));
    x.dispose();
    x.animate_with_on_complete(with_timing(4.0, 100, EasingCurve::Linear), record("f"));
    // A callback may start the next animation (runs outside the arena lock).
    let y = values.create(0.0);
    let chained = Arc::new(AtomicU32::new(0));
    let c = Arc::clone(&chained);
    y.animate_with_on_complete(with_timing(1.0, 50, EasingCurve::Linear), move |_| {
        c.fetch_add(1, Ordering::SeqCst);
        y.animate(with_timing(0.0, 50, EasingCurve::Linear));
    });
    run_until_idle(values);
    assert_eq!(
        *log.lock().unwrap(),
        [("a", false), ("b", true), ("c", false), ("d", false), ("e", false), ("f", false)]
    );
    assert_eq!((chained.load(Ordering::SeqCst), y.get()), (1, 0.0));
}

#[test]
fn disposal_freezes_dependents_and_invalidates_handles() {
    let values = MotionValues::new();
    let x = values.create(10.0);
    let mapped = values.derived(x, ScalarMapping::Affine { scale: 3.0, offset: 0.0 });
    x.dispose();
    assert!(!x.is_live());
    assert_eq!((x.get(), x.velocity()), (0.0, 0.0));
    x.set(5.0); // no-op
    let reused = values.create(99.0);
    assert_eq!(reused.id(), x.id(), "the slot is recycled");
    assert_ne!(reused, x, "with a new generation");
    assert_eq!((reused.get(), x.get()), (99.0, 0.0));
    assert_eq!(mapped.get(), 30.0, "dependent keeps its last value instead of reading the new slot");
    // A frozen dependent becomes settable.
    mapped.set(1.0);
    assert_eq!(mapped.get(), 1.0);
}

#[test]
fn derived_values_ignore_set_and_animate() {
    let values = MotionValues::new();
    let x = values.create(1.0);
    let v = values.velocity_of(x);
    let follower = values.spring(x, SpringSpec::snappy());
    v.set(5.0);
    follower.animate(with_timing(9.0, 10, EasingCurve::Linear));
    assert_eq!((v.get(), follower.get()), (0.0, 1.0));
}

#[test]
fn owner_checked_unbind_keeps_a_replacing_binding() {
    let values = MotionValues::new();
    let node = NodeId::new(3, 0);
    let (old, new) = (values.create(1.0), values.create(2.0));
    values.bind(node, MotionChannel::Opacity, old);
    values.bind(node, MotionChannel::Opacity, new);
    values.unbind_value(node, MotionChannel::Opacity, old);
    let bound: Vec<u32> = values.with_arena_ref(|a| a.bindings_of(node).iter().map(|b| b.value).collect());
    assert_eq!(bound, [new.id().0], "the stale owner's cleanup leaves the replacement bound");
    values.unbind_value(node, MotionChannel::Opacity, new);
    assert!(values.with_arena_ref(|a| a.bindings().is_empty()));
}

#[test]
fn reduced_motion_snaps_instant_animations() {
    let values = MotionValues::new();
    values.set_preference(MotionPreference::Reduce);
    let x = values.create(0.0);
    x.animate(with_sequence([
        with_timing(50.0, 300, EasingCurve::Ease),
        with_repeat(with_spring(80.0, SpringSpec::bouncy()), Repeat::Infinite, true),
    ]));
    assert_eq!(x.get(), 80.0, "lands on the final state at once");
    assert!(!values.tick(DT));

    let y = values.create(0.0);
    values.set_preference(MotionPreference::Full);
    y.animate(with_timing(10.0, 1000, EasingCurve::Linear));
    values.tick(DT);
    assert!(y.get() < 1.0);
    values.set_preference(MotionPreference::Reduce);
    assert!(!values.tick(DT), "switching mid-flight finishes it");
    assert_eq!(y.get(), 10.0);
}

#[test]
fn tick_hook_publishes_bindings_and_idles_at_rest() {
    let values = MotionValues::new();
    let mut store = NodeStore::new();
    let (a, b) = {
        let mut tx = store.tx();
        let (a, b) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut ChangeSet::default());
        (a, b)
    };
    let x = values.create(0.0);
    let scale = values.derived(x, ScalarMapping::Affine { scale: 0.001, offset: 1.0 });
    let fade = values.create(1.0);
    let bg = values.derived_color(
        x,
        ColorMapping::interpolate(&[0.0, 100.0], &[ColorRgba::BLACK, ColorRgba::WHITE], Extrapolation::Clamp),
    );
    values.bind(a, MotionChannel::TranslateX, x);
    values.bind(a, MotionChannel::ScaleX, scale);
    values.bind(a, MotionChannel::ScaleY, scale);
    values.bind(b, MotionChannel::Opacity, fade);
    values.bind(b, MotionChannel::Background, bg);
    // Mismatched kinds are rejected in release builds and assert in debug builds.
    if !cfg!(debug_assertions) {
        values.bind(b, MotionChannel::Background, fade);
    }

    let mut hook = MotionValueTickHook::new(values);
    assert!(hook.has_publish_overrides());
    let mut out = ScenePublishOverrides::default();
    let collect = |hook: &mut MotionValueTickHook, out: &mut ScenePublishOverrides| {
        out.clear();
        hook.collect_publish_overrides(out);
    };
    collect(&mut hook, &mut out);
    assert_eq!(out.entries.len(), 2, "one composed override per node");
    let ov_a = out.entries.iter().find(|e| e.node == a).unwrap();
    assert_eq!(ov_a.mask, OVERRIDE_TRANSLATE_X | OVERRIDE_SCALE_X | OVERRIDE_SCALE_Y);
    let ov_b = out.entries.iter().find(|e| e.node == b).unwrap();
    assert_eq!(ov_b.mask, OVERRIDE_OPACITY | OVERRIDE_BACKGROUND);
    assert_eq!((ov_b.opacity, ov_b.background), (1.0, ColorRgba::BLACK));
    assert!(hook.take_publish_dirty());
    assert!(!hook.take_publish_dirty());
    assert_eq!(hook.demand(), TickDemand::Idle);

    x.animate(with_timing(100.0, 200, EasingCurve::Linear));
    fade.animate(with_timing(0.0, 100, EasingCurve::Linear));
    assert_eq!(hook.demand(), TickDemand::NextFrame);
    let mut tx = store.tx();
    assert_eq!(hook.tick(&mut tx, 0.1, 100), TickDemand::NextFrame);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    assert!(changes.created.is_empty() && changes.touched.is_empty(), "no NodeStore commits");
    assert!(hook.take_publish_dirty());
    collect(&mut hook, &mut out);
    let ov_a = out.entries.iter().find(|e| e.node == a).unwrap();
    assert!((ov_a.transform.translate_x - 50.0).abs() < 1e-3);
    assert!((ov_a.transform.scale_x - 1.05).abs() < 1e-4 && ov_a.transform.scale_y == ov_a.transform.scale_x);
    let ov_b = out.entries.iter().find(|e| e.node == b).unwrap();
    assert_eq!(ov_b.opacity, 0.0);
    assert_eq!(ov_b.background, ColorRgba::rgb(128, 128, 128));

    assert_eq!(hook.tick(&mut store.tx(), 0.2, 300), TickDemand::Idle, "settled → idle");

    values.unbind(b, MotionChannel::Opacity);
    collect(&mut hook, &mut out);
    assert_eq!(out.settled_visual, [b], "hosts restore the authored opacity");
    assert_eq!(out.entries.iter().find(|e| e.node == b).unwrap().mask, OVERRIDE_BACKGROUND);

    // Removed nodes drop their bindings on the next tick.
    let mut tx = store.tx();
    tx.remove(a);
    tx.commit_into(&mut ChangeSet::default());
    hook.tick(&mut store.tx(), DT, 400);
    collect(&mut hook, &mut out);
    assert!(out.entries.iter().all(|e| e.node != a));
    assert!(out.settled_transform.contains(&a));

    // Nothing runs and nothing waits to publish: switching to reduced motion needs no frame.
    let _ = hook.take_publish_dirty();
    assert_eq!(hook.set_reduced_motion(true), TickDemand::Idle);
    x.animate(with_timing(0.0, 500, EasingCurve::Linear));
    assert_eq!(x.get(), 0.0, "reduced motion applies through the hook");
}

#[test]
fn one_hundred_moving_followers_tick_without_allocating() {
    let arena = MotionValues::new();
    let mut followers = Vec::with_capacity(100);
    for i in 0..100 {
        let x = arena.create(0.0);
        x.animate(with_repeat(with_timing(100.0, 400 + i, EasingCurve::EaseInOut), Repeat::Infinite, true));
        followers.push(arena.spring(x, SpringSpec::snappy()));
    }
    for _ in 0..8 { arena.tick(DT); }
    let before = followers[0].get();
    let (_, allocations) = nativeview_test_support::count_allocs(|| {
        for _ in 0..100 { assert!(arena.tick(DT)); }
    });
    assert_eq!(allocations, 0);
    assert_ne!(before, followers[0].get());
    assert!(followers.iter().all(|v| v.get().is_finite()));
    arena.close();
}
