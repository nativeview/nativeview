//! Edge cases of the motion value graph: non-finite inputs, reversed repeats at rest and under
//! reduced motion, derived values of disposed / recycled / foreign sources, disposal of animated
//! and color graphs, and the observer notifications presentation layers rely on.

use std::sync::{Arc, Mutex};

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_engine::{FrameTickHook, ScenePublishOverrides, TickDemand, OVERRIDE_BACKGROUND};
use nativeview_motion::value::{
    interpolate, interpolate_color, with_clamp, with_repeat, with_spring, with_timing, ColorMapping,
    Extrapolation, MotionChannel, MotionValueArena, MotionValueId, MotionValueObserver, Repeat,
    ScalarMapping, ValueKind,
};
use nativeview_motion::{EasingCurve, MotionPreference, MotionValueTickHook, MotionValues, SpringSpec};
use nativeview_store::NodeStore;

use super::run_until_idle;

const FULL: MotionPreference = MotionPreference::Full;
const REDUCE: MotionPreference = MotionPreference::Reduce;

#[test]
fn non_finite_targets_play_toward_the_sanitized_end() {
    let timing = with_timing(f32::NAN, 100, EasingCurve::Linear).start(3.0, 0.0, FULL);
    assert_eq!(timing.value(), 3.0);
    for t in [0.0, 0.03, 0.05, 0.0999, 0.2] {
        assert_eq!(timing.eval_at(t), (3.0, 0.0), "t = {t}: a NaN target holds the start");
    }
    let timing = with_timing(f32::INFINITY, 100, EasingCurve::EaseInOut).start(3.0, 0.0, FULL);
    assert!((0..=20).all(|i| timing.eval_at(i as f32 * 0.01).0 == 3.0));
    // A spring heads for its sanitized target (0) the whole way, not only once settled.
    let spring = with_spring(f32::NAN, SpringSpec::snappy()).start(10.0, 0.0, FULL);
    for i in 0..=200 {
        let (v, vel) = spring.eval_at(i as f32 / 100.0);
        assert!(v.is_finite() && vel.is_finite() && (-1.0..=10.0).contains(&v), "t = {}: {v}", i as f32 / 100.0);
    }
    assert_eq!(spring.final_value(), Some(0.0));
}

#[test]
fn reversed_repeats_end_where_the_body_starts_with_its_launch_slope() {
    // Two alternating iterations of a 0 → 100 linear ramp end back at 0, moving backwards.
    let ramp = with_repeat(with_timing(100.0, 200, EasingCurve::Linear), Repeat::Finite(2), true).start(0.0, 0.0, FULL);
    let end = ramp.span(ramp.animation().root());
    assert_eq!(end.end, 0.0);
    assert!((end.end_velocity + 500.0).abs() < 1.0, "returning slope, got {}", end.end_velocity);
    let before = ramp.eval_at(0.3999);
    assert!(before.0 < 0.1 && (before.1 + 500.0).abs() < 1.0);

    // A clamp around the body starts inside its bounds; the reversed end must too (no snap from
    // 10 to 0 at the last instant).
    let clamped = with_repeat(
        with_clamp(10.0, 90.0, with_timing(100.0, 200, EasingCurve::Linear)),
        Repeat::Finite(2),
        true,
    )
    .start(0.0, 0.0, FULL);
    assert_eq!(clamped.eval_at(0.3999).0, 10.0);
    assert_eq!(clamped.eval_at(0.4).0, 10.0);
    assert_eq!(clamped.final_value(), Some(10.0));
    for i in 0..=400 {
        let v = clamped.eval_at(i as f32 / 1000.0).0;
        assert!((10.0..=90.0).contains(&v), "t = {} ms: {v}", i);
    }
}

#[test]
fn reduced_motion_keeps_the_iteration_count_of_alternating_repeats() {
    let pulse = |n| with_repeat(with_timing(100.0, 200, EasingCurve::Linear), Repeat::Finite(n), true);
    // Even counts return to the start, odd counts rest at the far end, like full motion.
    for (n, rest) in [(1, 100.0), (2, 0.0), (3, 100.0), (4, 0.0)] {
        let reduced = pulse(n).start(0.0, 0.0, REDUCE);
        assert_eq!(reduced.final_value(), Some(rest), "Finite({n}) reduced");
        assert_eq!(reduced.duration_s(), 0.0);
        assert_eq!(pulse(n).start(0.0, 0.0, FULL).final_value(), Some(rest), "Finite({n}) full");
    }
    // A clamped body rests on its clamped start.
    let clamped = with_repeat(with_clamp(10.0, 90.0, with_timing(100.0, 200, EasingCurve::Linear)), Repeat::Finite(2), true);
    assert_eq!(clamped.start(0.0, 0.0, REDUCE).final_value(), Some(10.0));
    // Switching to reduced motion mid-flight re-resolves to the same resting value.
    let values = MotionValues::new();
    let x = values.create(0.0);
    x.animate(pulse(2));
    values.tick(0.05);
    values.set_preference(REDUCE);
    values.tick(0.0);
    assert_eq!((x.get(), x.is_animating()), (0.0, false));
}

#[test]
fn non_finite_clamps_and_extrapolations_stay_finite() {
    let open = with_clamp(f32::INFINITY, f32::INFINITY, with_timing(50.0, 100, EasingCurve::Linear)).start(0.0, 0.0, FULL);
    assert_eq!(open.final_value(), Some(50.0), "a +inf minimum leaves the low side unbounded");
    assert_eq!(open.eval_at(0.05).0, 25.0);
    let swapped = with_clamp(f32::NEG_INFINITY, f32::NEG_INFINITY, with_timing(-50.0, 100, EasingCurve::Linear));
    assert_eq!(swapped.start(0.0, 0.0, FULL).final_value(), Some(-50.0));
    // Swapped bounds reorder to `[20, inf]`: a lower bound of 20, no upper bound.
    let real = with_clamp(f32::INFINITY, 20.0, with_timing(50.0, 100, EasingCurve::Linear)).start(0.0, 0.0, FULL);
    assert_eq!((real.eval_at(0.0).0, real.final_value()), (20.0, Some(50.0)));

    for x in [f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(interpolate(x, &[0.0, 1.0], &[5.0, 5.0], Extrapolation::Extend), 5.0);
        let edge = if x > 0.0 { 9.0 } else { 1.0 };
        assert_eq!(interpolate(x, &[0.0, 1.0], &[1.0, 9.0], Extrapolation::Extend), edge);
        assert_eq!(interpolate(x, &[0.0, 1.0], &[1.0, 9.0], Extrapolation::Identity), x);
        let (red, blue) = (ColorRgba::rgb(255, 0, 0), ColorRgba::rgb(0, 0, 255));
        let color = interpolate_color(x, &[0.0, 1.0], &[red, blue], Extrapolation::Extend);
        assert_eq!(color, if x > 0.0 { blue } else { red });
    }
}

#[test]
fn derived_values_of_dead_or_foreign_sources_never_attach_to_other_slots() {
    let values = MotionValues::new();
    let x = values.create(10.0);
    x.dispose();
    // `x`'s slot is first on the free list: a derived value must neither take it and point at
    // itself nor attach to the value that recycles it.
    let mapped = values.derived(x, ScalarMapping::Affine { scale: 2.0, offset: 1.0 });
    let follower = values.spring(x, SpringSpec::snappy());
    let tint = values.derived_color(
        x,
        ColorMapping::interpolate(&[0.0, 1.0], &[ColorRgba::BLACK, ColorRgba::WHITE], Extrapolation::Clamp),
    );
    let recycled = values.create(50.0);
    assert!([mapped.id(), follower.id(), tint.id()].iter().all(|&id| id != recycled.id() || id == x.id()));
    assert_eq!((mapped.get(), follower.get(), tint.get()), (1.0, 0.0, ColorRgba::BLACK), "frozen at a source reading 0");
    recycled.animate(with_timing(80.0, 100, EasingCurve::Linear));
    run_until_idle(values);
    assert_eq!((mapped.get(), follower.get(), tint.get()), (1.0, 0.0, ColorRgba::BLACK));
    assert_eq!(values.with_arena_ref(|a| a.kind(tint.id())).map(|k| k.is_color()), Some(true));

    // A source from another arena (with a slot index past this arena's end) never indexes this
    // arena: the derived value freezes at what it derives from the foreign value once.
    let other = MotionValues::new();
    let foreign = (0..32).fold(other.create(-1.0), |_, i| other.create(i as f32));
    let scaled = values.derived(foreign, ScalarMapping::Affine { scale: 10.0, offset: 0.0 });
    let speed = values.velocity_of(foreign);
    assert_eq!((scaled.get(), speed.get()), (310.0, 0.0));
    foreign.set(0.0);
    assert_eq!(scaled.get(), 310.0);
    // Binding a foreign or dead value is ignored.
    let node = NodeId::from_raw(7).unwrap();
    values.bind(node, MotionChannel::TranslateX, foreign);
    values.bind(node, MotionChannel::Opacity, x);
    assert!(values.with_arena_ref(|a| a.bindings().is_empty()));
    other.bind(node, MotionChannel::TranslateX, foreign);
    values.unbind_value(node, MotionChannel::TranslateX, scaled);
    assert_eq!(other.with_arena_ref(|a| a.bindings().len()), 1, "another arena's unbind cannot remove it");
}

type Log = Arc<Mutex<Vec<MotionValueId>>>;

struct Recorder(Log);

impl MotionValueObserver for Recorder {
    fn trajectory_changed(&mut self, _: &MotionValueArena, id: MotionValueId) {
        self.0.lock().expect("log").push(id);
    }

    fn binding_changed(&mut self, _: &MotionValueArena, _: NodeId, _: MotionChannel, _: bool) {}
}

fn observed(values: MotionValues) -> Log {
    let log = Log::default();
    values.with_arena(|a| a.set_observer(Box::new(Recorder(Arc::clone(&log)))));
    log
}

#[test]
fn disposal_keeps_frozen_colors_bound_and_notifies_every_frozen_root() {
    let values = MotionValues::new();
    let log = observed(values);
    let x = values.create(0.0);
    let tint = values.derived_color(
        x,
        ColorMapping::interpolate(&[0.0, 100.0], &[ColorRgba::BLACK, ColorRgba::WHITE], Extrapolation::Clamp),
    );
    let follower = values.spring(x, SpringSpec::gentle());
    let follower_px = values.derived(follower, ScalarMapping::Affine { scale: 1.0, offset: 5.0 });
    let node = NodeId::from_raw(3).unwrap();
    values.bind(node, MotionChannel::Background, tint);
    values.bind(node, MotionChannel::TranslateX, follower_px);
    x.set(100.0);
    values.tick(0.05);
    let (color, moving) = (tint.get(), follower.get());
    assert!(follower.is_animating() && moving > 0.0 && moving < 100.0);
    log.lock().unwrap().clear();

    x.dispose();
    let notified = log.lock().unwrap().clone();
    assert!(notified.contains(&tint.id()) && notified.contains(&follower.id()), "frozen roots are re-presented: {notified:?}");
    // The frozen color stays a color: still bound, still published as a background.
    assert_eq!(values.with_arena_ref(|a| a.kind(tint.id())).map(|k| matches!(k, ValueKind::FrozenColor)), Some(true));
    assert_eq!(tint.get(), color);
    let mut hook = MotionValueTickHook::new(values);
    let mut out = ScenePublishOverrides::default();
    hook.collect_publish_overrides(&mut out);
    let ov = out.entries.iter().find(|e| e.node == node).expect("binding survives");
    assert!(ov.mask & OVERRIDE_BACKGROUND != 0 && ov.background == color);
    // The follower stops where it was, at rest, and so does its mapped value.
    assert_eq!((follower.get(), follower.velocity(), follower.is_animating()), (moving, 0.0, false));
    assert_eq!(follower_px.get(), moving + 5.0);
    assert!(!values.tick(1.0 / 120.0), "nothing left to animate");
    // A recycled slot does not revive the frozen values.
    let reused = values.create(-40.0);
    assert_eq!(reused.id(), x.id());
    reused.animate(with_timing(40.0, 100, EasingCurve::Linear));
    run_until_idle(values);
    assert_eq!((tint.get(), follower.get()), (color, moving));
}

#[test]
fn followers_and_reduced_motion_notify_the_presentation_layer() {
    let values = MotionValues::new();
    let log = observed(values);
    let x = values.create(0.0);
    let follower = values.spring(x, SpringSpec::snappy());
    x.set(100.0);
    values.tick(1.0 / 120.0);
    assert!(follower.is_animating());
    log.lock().unwrap().clear();
    run_until_idle(values);
    assert!(!follower.is_animating());
    assert!(log.lock().unwrap().contains(&follower.id()), "a settled follower's trajectory ended");

    x.animate(with_timing(0.0, 1000, EasingCurve::Linear));
    values.tick(1.0 / 120.0);
    log.lock().unwrap().clear();
    values.set_preference(REDUCE);
    let notified = log.lock().unwrap().clone();
    assert!(notified.contains(&x.id()) && notified.contains(&follower.id()), "re-resolved trajectories: {notified:?}");
    assert_eq!(x.get(), 0.0, "re-resolved at once, not on the next frame");
}

#[test]
fn completion_callbacks_that_start_nothing_let_the_hook_idle() {
    let values = MotionValues::new();
    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        n
    };
    let x = values.create(0.0);
    values.bind(node, MotionChannel::TranslateX, x);
    x.animate_with_on_complete(with_timing(10.0, 50, EasingCurve::Linear), |_| {});
    let mut hook = MotionValueTickHook::new(values);
    let demand = (0..20).map(|_| hook.tick(&mut store.tx(), 0.02, 0)).find(|d| *d == TickDemand::Idle);
    assert_eq!(demand, Some(TickDemand::Idle), "the completing frame itself reports idle");
    assert!(hook.take_publish_dirty(), "the final value still publishes with that frame");
    assert_eq!(hook.demand(), TickDemand::Idle);
}

#[test]
fn a_stale_handle_never_unbinds_the_value_that_recycled_its_slot() {
    let values = MotionValues::new();
    let node = NodeId::from_raw(5).unwrap();
    let old = values.create(1.0);
    old.dispose();
    let fresh = values.create(2.0);
    assert_eq!(fresh.id(), old.id(), "the slot is recycled");
    values.bind(node, MotionChannel::TranslateX, fresh);
    values.unbind_value(node, MotionChannel::TranslateX, old);
    let bound = values.with_arena_ref(|a| a.bindings_of(node).iter().map(|b| b.value).collect::<Vec<_>>());
    assert_eq!(bound, [fresh.id().0], "the live binding survives the stale unbind");
    values.unbind_value(node, MotionChannel::TranslateX, fresh);
    assert!(values.with_arena_ref(|a| a.bindings_of(node).is_empty()));
}

#[test]
fn binding_a_settled_value_marks_it_for_publishing() {
    let values = MotionValues::new();
    let node = NodeId::from_raw(9).unwrap();
    let x = values.create(7.0);
    let mut hook = MotionValueTickHook::new(values);
    let drained = |values: MotionValues| {
        let mut out = Vec::new();
        values.with_arena(|a| a.drain_changed(|n, c| out.push((n, c))));
        out
    };
    let _ = drained(values);
    let _ = hook.take_publish_dirty();
    values.bind(node, MotionChannel::TranslateX, x);
    assert!(hook.take_publish_dirty(), "native hosts publish the new binding on the next frame");
    assert_eq!(drained(values), [(node, MotionChannel::TranslateX)], "Skia routes the newly bound settled value");
}

#[test]
fn reduced_motion_snapping_schedules_the_publish_frame() {
    let values = MotionValues::new();
    let x = values.create(0.0);
    values.bind(NodeId::from_raw(4).unwrap(), MotionChannel::TranslateX, x);
    let mut hook = MotionValueTickHook::new(values);
    x.animate(with_timing(50.0, 1000, EasingCurve::Linear));
    let _ = hook.take_publish_dirty();
    assert_eq!(hook.set_reduced_motion(true), TickDemand::NextFrame, "the snapped value must publish");
    assert_eq!((x.get(), x.is_animating()), (50.0, false));
    assert!(hook.take_publish_dirty());
}

#[test]
fn set_preference_notifies_each_trajectory_once() {
    let values = MotionValues::new();
    let log = observed(values);
    let x = values.create(0.0);
    let y = values.create(0.0);
    x.animate(with_timing(10.0, 1000, EasingCurve::Linear));
    y.animate(with_spring(10.0, SpringSpec::gentle()));
    log.lock().unwrap().clear();
    values.set_preference(REDUCE);
    let mut notified = log.lock().unwrap().clone();
    let total = notified.len();
    notified.sort_by_key(|id| id.0);
    notified.dedup();
    assert_eq!(total, notified.len(), "no duplicate trajectory notifications");
    assert!(notified.contains(&x.id()) && notified.contains(&y.id()));
}

#[test]
fn instant_animations_of_an_idle_bound_value_publish_their_target() {
    // Reduced motion (and a 0 ms timing) lands `animate` on its target at once: nothing is left
    // to tick, so the start itself must mark the value for publishing or an idle runtime never
    // shows it.
    for (preference, animation) in [
        (REDUCE, with_timing(50.0, 1000, EasingCurve::Linear)),
        (FULL, with_timing(50.0, 0, EasingCurve::Linear)),
    ] {
        let values = MotionValues::new();
        values.set_preference(preference);
        let x = values.create(0.0);
        values.bind(NodeId::from_raw(4).unwrap(), MotionChannel::TranslateX, x);
        let mut hook = MotionValueTickHook::new(values);
        let _ = hook.take_publish_dirty();
        x.animate(animation);
        assert_eq!(x.get(), 50.0, "{preference:?}: the animation snaps to its target");
        assert_eq!(hook.demand(), TickDemand::NextFrame, "{preference:?}: the idle runtime wakes for the publish frame");
        assert!(hook.take_publish_dirty(), "{preference:?}: the snapped value publishes");
    }
}

#[test]
fn proximity_resets_touch_and_clip_reverses_without_relayout_or_allocation() {
    use nativeview_engine::tracker::PointerType;
    use nativeview_motion::{ClipUncover, ProximityField};
    let arena = MotionValues::new();
    let mut field = ProximityField::new(arena.create(0.0), 72.0, SpringSpec::snappy());
    let clip = ClipUncover::new(arena.create(0.0), SpringSpec::gentle());
    field.update(PointerType::Mouse, [0.0, 0.0], [0.0, 0.0]);
    clip.set_open(true);
    arena.tick(0.05);
    assert!(field.value().get() > 0.0);
    let at = clip.rect(160.0, 40.0, false);
    assert!(at.width > 0.0 && at.width < 160.0);
    assert_eq!(clip.rect(160.0, 40.0, true).x, 160.0 - at.width);
    let v = clip.progress().velocity();
    clip.set_open(false);
    assert_eq!(clip.rect(160.0, 40.0, false), at);
    assert_eq!(clip.progress().velocity(), v);
    field.update(PointerType::Touch, [0.0; 2], [0.0; 2]);
    assert_eq!(field.value().get(), 0.0);
    let (_, allocations) = nativeview_test_support::count_allocs(|| {
        for i in 0..100 {
            field.update(PointerType::Mouse, [i as f32, 0.0], [50.0, 0.0]);
            arena.tick(1.0 / 120.0);
            std::hint::black_box(clip.rect(160.0, 40.0, false));
        }
    });
    assert_eq!(allocations, 0);
    arena.set_preference(REDUCE);
    field.update(PointerType::Pen, [0.0; 2], [0.0; 2]);
    assert_eq!(field.value().get(), 0.0);
    clip.set_open(true);
    assert_eq!(clip.rect(160.0, 40.0, true).width, 160.0);
    arena.close();
}

#[test]
fn inline_tables_match_slice_sampling_bit_for_bit_at_every_capacity() {
    use nativeview_motion::value::{ColorLut, InterpolateLut};
    let stops = [-1.0, 0.0, 0.0, 0.5, 1.0, 2.0, 3.0, 4.0];
    let outputs = [-0.0, -4.0, 8.0, 0.5, f32::MIN_POSITIVE, 0.0, 100.0, -1.0];
    let colors = stops.map(|s: f32| ColorRgba::rgba(5, 200, 80, (s * 60.0) as u8));
    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        for mode in [Extrapolation::Clamp, Extrapolation::Identity, Extrapolation::Extend] {
            for n in 0..=stops.len() {
                let scalar = InterpolateLut::new(&stops, &outputs[..n], mode);
                let color = ColorLut::new(&stops[..n], &colors, mode);
                assert_eq!(scalar.input(), &stops[..n]);
                assert_eq!(color.output(), &colors[..n]);
                for value in [f32::NEG_INFINITY, -2.0, -0.0, 0.2, 1.0, 4.0, 5.0, f32::INFINITY, f32::NAN] {
                    assert_eq!(scalar.eval(value).to_bits(), interpolate(value, &stops, &outputs[..n], mode).to_bits());
                    assert_eq!(color.eval(value), interpolate_color(value, &stops[..n], &colors, mode));
                }
            }
        }
    });
    assert_eq!(allocs, 0);
}

#[test]
fn binding_observers_see_committed_changes_in_epoch_order() {
    use nativeview_abi::NV_PARAM_OVERRIDE_F32;
    type Change = (u64, bool, bool);
    struct Bindings(Arc<Mutex<Vec<Change>>>);
    impl MotionValueObserver for Bindings {
        fn trajectory_changed(&mut self, _: &MotionValueArena, _: MotionValueId) {}
        fn binding_changed(&mut self, arena: &MotionValueArena, node: NodeId, channel: MotionChannel, bound: bool) {
            assert_eq!(channel, MotionChannel::Opacity);
            assert_eq!(!arena.bindings_of(node).is_empty(), bound);
            self.0.lock().unwrap().push((arena.override_epoch(), false, bound));
        }
        fn param_binding_changed(&mut self, arena: &MotionValueArena, node: NodeId, key: u64, bound: bool) {
            assert_eq!(key, 42);
            assert_eq!(!arena.param_bindings_of(node).is_empty(), bound);
            self.0.lock().unwrap().push((arena.override_epoch(), true, bound));
        }
    }
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut arena = MotionValueArena::new();
    let (value, _) = arena.create(1.0);
    arena.set_observer(Box::new(Bindings(log.clone())));
    let epoch = arena.override_epoch();
    let node = NodeId::new(1, 0);
    assert!(arena.bind(node, MotionChannel::Opacity, value));
    assert!(arena.bind_param(node, 42, NV_PARAM_OVERRIDE_F32, [value; 4]));
    arena.unbind(node, MotionChannel::Opacity);
    arena.unbind_param(node, 42);
    arena.unbind_param(node, 42);
    assert_eq!(*log.lock().unwrap(), [
        (epoch + 1, false, true), (epoch + 2, true, true),
        (epoch + 3, false, false), (epoch + 4, true, false),
    ]);
}
