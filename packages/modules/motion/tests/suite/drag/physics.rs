//! `DragController` physics without a gesture engine.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_motion::value::MotionValue;
use nativeview_motion::{
    DecaySpec, DragAxis, DragBounds, DragConfig, DragController, DragState, MotionPreference, MotionValues,
    RubberBandSpec, DEFAULT_ELASTIC_VIEWPORT,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use super::settle;

const VP: f32 = DEFAULT_ELASTIC_VIEWPORT;

fn pair(values: MotionValues) -> (MotionValue<f32>, MotionValue<f32>) {
    (values.create(0.0), values.create(0.0))
}

fn drag(config: DragConfig) -> (MotionValues, DragController) {
    let values = MotionValues::new();
    let (x, y) = pair(values);
    (values, DragController::new(config, x, y))
}

#[track_caller]
fn close(a: f32, b: f32, eps: f32) {
    assert!((a - b).abs() <= eps, "{a} != {b} (±{eps})");
}

#[test]
fn each_axis_mode_moves_only_its_axes() {
    for (axis, want) in [(DragAxis::X, (30.0, 0.0)), (DragAxis::Y, (0.0, -20.0)), (DragAxis::Both, (30.0, -20.0))] {
        let (_, mut d) = drag(DragConfig::new().axis(axis));
        d.begin();
        d.update(30.0, -20.0);
        assert_eq!((d.x().get(), d.y().get()), want, "{axis:?}");
        assert!(d.is_dragging());
        d.update(f32::NAN, f32::INFINITY);
        assert_eq!((d.x().get(), d.y().get()), want, "{axis:?}: non-finite translations are ignored");
    }
}

#[test]
fn overscroll_rubber_bands_or_stops_without_elastic() {
    let rb = RubberBandSpec::APPLE;
    let (_, mut d) = drag(DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0));
    d.update(-100.0, 0.0);
    close(d.x().get(), rb.forward(-100.0, VP), 1e-4);
    d.update(450.0, 0.0);
    close(d.x().get(), 300.0 + rb.forward(150.0, VP), 1e-4);
    assert!(d.x().get() < 450.0);

    let (_, mut d) = drag(DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0).elastic_viewport(1000.0));
    d.update(-100.0, 0.0);
    close(d.x().get(), rb.forward(-100.0, 1000.0), 1e-4);

    let (_, mut d) = drag(DragConfig::new().bounds(DragBounds::rect(0.0, 300.0, -50.0, 50.0)).elastic(None));
    d.update(-100.0, 80.0);
    assert_eq!((d.x().get(), d.y().get()), (0.0, 50.0), "hard clamp");
}

#[test]
fn regrabbing_an_overscrolled_value_continues_without_a_jump() {
    let rb = RubberBandSpec::APPLE;
    let (values, mut d) = drag(DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0));
    d.update(-160.0, 0.0);
    d.release(0.0, 0.0);
    for _ in 0..3 {
        values.tick(1.0 / 120.0);
    }
    let caught = d.x().get();
    assert!(caught < 0.0 && d.x().is_animating(), "still springing back: {caught}");
    d.begin();
    assert!(!d.x().is_animating(), "the contact catches the spring");
    assert_eq!(d.x().get(), caught);
    d.update(0.0, 0.0);
    close(d.x().get(), caught, 1e-3);
    // Moving on follows the same curve from the caught position's unresisted equivalent.
    d.update(-10.0, 0.0);
    close(d.x().get(), rb.forward(rb.inverse(caught, VP) - 10.0, VP), 1e-3);
    d.update(40.0, 0.0);
    let back = rb.inverse(caught, VP) + 40.0;
    close(d.x().get(), if back > 0.0 { back } else { rb.forward(back, VP) }, 1e-3);
}

#[test]
fn bounce_back_springs_into_the_bound_with_the_resisted_release_velocity() {
    let rb = RubberBandSpec::APPLE;
    let (values, mut d) = drag(DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0));
    d.update(-120.0, 0.0);
    let slope = (rb.forward(-119.5, VP) - rb.forward(-120.5, VP)) / 1.0;
    d.release(-900.0, 0.0);
    close(d.x().velocity(), -900.0 * slope, 1e-2);
    let start = d.x().get();
    values.tick(1.0 / 120.0);
    assert!(d.x().get() < start, "keeps moving outward before it turns: {} vs {start}", d.x().get());
    settle(values);
    assert_eq!(d.x().get(), 0.0);
}

fn release_at(config: DragConfig, at: f32, v: f32) -> (f32, DragState) {
    let (values, mut d) = drag(config);
    let ended = Rc::new(RefCell::new(None));
    let e = Rc::clone(&ended);
    d = d.on_end(move |s| *e.borrow_mut() = Some(*s));
    d.update(0.0, at);
    d.release(0.0, v);
    if d.y().is_animating() {
        assert_eq!(d.y().velocity(), v, "the release animation launches with the finger");
    }
    settle(values);
    let state = ended.borrow().expect("on_end");
    (d.y().get(), state)
}

#[test]
fn snap_points_pick_the_detent_nearest_to_the_projected_stop() {
    let sheet = || DragConfig::new().axis(DragAxis::Y).bounds_y(0.0, 600.0).snap_points_y([600.0, f32::NAN, 0.0, 300.0, 300.0]);
    assert_eq!(sheet().snap_points()[1], [0.0, 300.0, 600.0], "sanitized");
    let decay = DecaySpec::apple();
    for (at, v, want) in [
        (280.0, 30.0, 300.0),  // released slowly: the nearest detent
        (280.0, -2_000.0, 0.0), // flung up: the next detent the momentum reaches
        (120.0, 1_500.0, 600.0),
        (120.0, 0.0, 0.0),
        (440.0, 0.0, 300.0),
        (440.0, 400.0, 600.0),
    ] {
        let (rest, state) = release_at(sheet(), at, v);
        let projected = at + decay.projected_distance(v);
        assert_eq!(rest, want, "{at} @ {v} dp/s (projects to {projected})");
        assert_eq!((state.target_y, state.velocity_y), (want, v));
    }
    // Snap points outside the bounds clamp to them.
    let (rest, _) = release_at(DragConfig::new().axis(DragAxis::Y).bounds_y(0.0, 250.0).snap_points_y([0.0, 400.0]), 230.0, 0.0);
    assert_eq!(rest, 250.0);
    // Halfway between two detents rests on the lower one.
    let (rest, _) = release_at(DragConfig::new().axis(DragAxis::Y).snap_points_y([0.0, 400.0]), 200.0, 0.0);
    assert_eq!(rest, 0.0);
}

/// Released from overscroll, a value with detents settles on a detent (never on a bare bound
/// between inset detents), projected with the resisted velocity it moved at.
#[test]
fn overscroll_releases_onto_the_detent_the_resisted_fling_reaches() {
    let sheet = || DragConfig::new().axis(DragAxis::Y).bounds_y(0.0, 600.0).snap_points_y([100.0, 300.0, 500.0]);
    let decay = DecaySpec::apple();
    for (raw, v, want) in [(-80.0, 0.0, 100.0), (-80.0, 1_500.0, 300.0), (-80.0, 6_000.0, 500.0), (700.0, 0.0, 500.0), (700.0, -2_000.0, 300.0)] {
        let (values, mut d) = drag(sheet());
        let ended = Rc::new(RefCell::new(None));
        let e = Rc::clone(&ended);
        d = d.on_end(move |s| *e.borrow_mut() = Some(*s));
        d.update(0.0, raw);
        let pos = d.y().get();
        assert!(!(0.0..=600.0).contains(&pos), "overscrolled: {pos}");
        d.release(0.0, v);
        let launch = d.y().velocity();
        assert!(launch.abs() <= v.abs() && launch.signum() * v.signum() >= 0.0, "resisted launch velocity: {launch}");
        let projected = pos + decay.projected_distance(launch);
        settle(values);
        assert_eq!(d.y().get(), want, "{raw} @ {v} dp/s (shown {pos}, projects to {projected})");
        assert_eq!(ended.borrow().expect("on_end").target_y, want);
    }
}

/// Momentum is decided by the decay's own sanitized threshold, so an unsanitized
/// `stop_velocity_eps` (NaN, negative) neither blocks a fling nor launches one at rest.
#[test]
fn momentum_uses_the_decays_sanitized_stop_threshold() {
    for eps in [f32::NAN, -1.0, 0.0] {
        let spec = DecaySpec { stop_velocity_eps: eps, ..DecaySpec::apple() };
        let (values, mut d) = drag(DragConfig::new().axis(DragAxis::X).momentum(Some(spec)));
        d.update(10.0, 0.0);
        d.release(800.0, 0.0);
        assert!(d.x().is_animating(), "eps {eps}: a fling coasts");
        settle(values);
        close(d.x().get(), 10.0 + spec.projected_distance(800.0), 0.5);

        let (_, mut d) = drag(DragConfig::new().axis(DragAxis::X).momentum(Some(spec)));
        d.update(10.0, 0.0);
        d.release(0.0, 0.0);
        assert!(!d.x().is_animating(), "eps {eps}: a release at rest stays");
    }
}

#[test]
fn momentum_coasts_and_springs_into_a_bound_it_would_fly_past() {
    let decay = DecaySpec::apple();
    let (rest, state) = release_at(DragConfig::new().axis(DragAxis::Y), 0.0, 1_000.0);
    close(rest, decay.projected_distance(1_000.0), 1e-2);
    close(state.target_y, rest, 1e-2);

    let bounded = DragConfig::new().axis(DragAxis::Y).bounds_y(0.0, 300.0);
    let (values, mut d) = drag(bounded.clone());
    d.update(0.0, 100.0);
    d.release(0.0, 3_000.0);
    let mut peak = 0.0f32;
    while values.tick(1.0 / 120.0) {
        peak = peak.max(d.y().get());
    }
    assert!(peak > 300.0, "overshoots into the elastic bound: {peak}");
    assert_eq!(d.y().get(), 300.0);

    let (values, mut d) = drag(bounded.elastic(None));
    d.update(0.0, 100.0);
    d.release(0.0, 3_000.0);
    while values.tick(1.0 / 120.0) {
        assert!(d.y().get() <= 300.0, "a hard bound stops the decay at the wall");
    }
    assert_eq!(d.y().get(), 300.0);

    // Below the decay's stop velocity, or without momentum, the value stays put.
    let (rest, _) = release_at(DragConfig::new().axis(DragAxis::Y), 50.0, 0.1);
    assert_eq!(rest, 50.0);
    let (values, mut d) = drag(DragConfig::new().axis(DragAxis::Y).momentum(None));
    d.update(0.0, 50.0);
    d.release(f32::NAN, 2_000.0);
    assert!(!d.y().is_animating() && !values.tick(1.0 / 120.0));
    assert_eq!(d.y().get(), 50.0);
}

#[test]
fn a_contact_catches_a_running_fling() {
    let (values, mut d) = drag(DragConfig::new().axis(DragAxis::X));
    d.update(10.0, 0.0);
    d.release(2_000.0, 0.0);
    for _ in 0..10 {
        values.tick(1.0 / 120.0);
    }
    let caught = d.x().get();
    d.begin();
    assert!(!values.tick(1.0 / 120.0), "nothing runs after the catch");
    assert_eq!(d.x().get(), caught);
    // A tap (no move) settles silently: no callbacks, nothing to spring back from.
    d.release(0.0, 0.0);
    assert_eq!(d.x().get(), caught);
}

#[test]
fn reduced_motion_settles_instantly_unless_opted_out() {
    let config = DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 600.0).snap_points_x([0.0, 600.0]);
    let (values, mut d) = drag(config.clone());
    values.set_preference(MotionPreference::Reduce);
    d.update(-80.0, 0.0);
    d.release(-500.0, 0.0);
    assert_eq!((d.x().get(), d.x().is_animating()), (0.0, false), "overscroll snaps back at once");
    d.update(400.0, 0.0);
    d.release(0.0, 0.0);
    assert_eq!((d.x().get(), d.x().is_animating()), (600.0, false), "no oscillation, no momentum frames");

    let (values, mut d) = drag(config.reduced_motion_instant(false));
    values.set_preference(MotionPreference::Reduce);
    d.update(400.0, 0.0);
    d.release(0.0, 0.0);
    assert!(d.x().is_animating(), "opted out: plays normally");
    settle(values);
    assert_eq!(d.x().get(), 600.0);
}

#[test]
fn callbacks_report_start_moves_and_release_targets() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let (a, b, c) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
    let (_, d) = drag(DragConfig::new().axis(DragAxis::X).snap_points_x([0.0, 100.0]));
    let mut d = d
        .on_start(move |s| a.borrow_mut().push(format!("start {}", s.x)))
        .on_move(move |s| b.borrow_mut().push(format!("move {}", s.x)))
        .on_end(move |s| c.borrow_mut().push(format!("end {} -> {}", s.x, s.target_x)));
    d.begin();
    d.release(0.0, 0.0);
    assert!(log.borrow().is_empty(), "a tap fires nothing");
    d.update(30.0, 0.0);
    d.update(70.0, 0.0);
    d.cancel();
    d.cancel();
    assert_eq!(*log.borrow(), ["start 30", "move 30", "move 70", "end 70 -> 100"]);
}

#[test]
fn bounds_and_snap_points_are_sanitized() {
    assert_eq!(DragBounds::x(300.0, 0.0).ranges()[0], (0.0, 300.0), "swapped");
    assert_eq!(DragBounds::y(f32::NAN, 10.0).ranges()[1], (f32::NEG_INFINITY, 10.0));
    assert_eq!(DragBounds::x(f32::INFINITY, f32::INFINITY).ranges()[0], (f32::NEG_INFINITY, f32::INFINITY));
    let raw = DragBounds { min_x: 5.0, max_x: -5.0, ..DragBounds::UNBOUNDED };
    assert_eq!(raw.ranges()[0], (-5.0, 5.0), "fields written directly are sanitized on use");
    let c = DragConfig::new().snap_points_x(vec![f32::INFINITY, 2.0, -1.0, 2.0]).elastic_viewport(-3.0);
    assert_eq!((c.snap_points()[0], c.elastic_viewport_dp()), (&[-1.0, 2.0][..], VP));
}

#[test]
fn drag_updates_allocate_nothing() {
    assert_counts_only_this_thread();
    let moves = Rc::new(std::cell::Cell::new(0u32));
    let m = Rc::clone(&moves);
    let (_, d) = drag(DragConfig::new().bounds(DragBounds::rect(0.0, 300.0, 0.0, 300.0)).snap_points_x([0.0, 300.0]));
    let mut d = d.on_move(move |_| m.set(m.get() + 1));
    // Warm-up: the first samples size the value's velocity tracking.
    d.begin();
    for t in [1.0, 2.0, 3.0] {
        d.update(t, t);
    }
    let (_, allocs) = count_allocs(|| {
        for i in 0..240 {
            let t = i as f32 * 3.0 - 200.0;
            d.update(t, -t);
        }
    });
    assert_eq!(allocs, 0, "active drag updates (rubber band included) allocate");
    assert_eq!(moves.get(), 243);
}

#[test]
fn direct_and_value_drags_regrab_the_same_raw_coordinates_bit_for_bit() {
    use nativeview_motion::{direct::DirectMotionEngine, spec::{self, MotionHybrid}};
    for elastic in [None, Some(RubberBandSpec::APPLE)] {
        let config = DragConfig::new().bounds_x(0.0, 100.0).bounds_y(100.0, 0.0).elastic(elastic);
        let (_values, mut controller) = drag(config);
        controller.x().set(-10.0);
        controller.y().set(110.0);
        let mut engine = DirectMotionEngine::new();
        engine.drag_configure(spec::DragConfig {
            axis: spec::DragAxis::Both,
            bounds: spec::DragBounds { min_x: 0.0, max_x: 100.0, min_y: 100.0, max_y: 0.0 },
            elastic: elastic.map(|r| spec::RubberBandSpec { c: r.c, min_viewport: r.min_viewport }),
            elastic_viewport: VP,
            momentum: None,
            spring: spec::SpringSpec::default(),
            snap_points_x: Vec::new(),
            snap_points_y: Vec::new(),
        }, -10.0, 110.0);
        let raw = elastic.map_or(-10.0, |rb| rb.inverse(-10.0, VP));
        let (_, allocations) = count_allocs(|| {
            controller.begin();
            engine.drag_begin();
            for delta in [0.0, -30.0, 5.0, 70.0, 200.0, -500.0, f32::MAX] {
                let shown = |raw: f32| {
                    let edge = raw.clamp(0.0, 100.0);
                    elastic.map_or(edge, |rb| edge + rb.forward(raw - edge, VP))
                };
                let expected = [shown(raw + delta), shown((100.0 - raw) - delta)].map(f32::to_bits);
                controller.update(delta, -delta);
                let state = engine.drag_update(delta, -delta);
                assert_eq!([state.x, state.y].map(f32::to_bits), expected);
                assert_eq!([controller.x().get(), controller.y().get()].map(f32::to_bits), expected);
            }
        });
        assert_eq!(allocations, 0);
    }
}

/// The solver of the other languages treats a contact that never moves like [`DragController`].
#[test]
fn direct_contacts_that_never_move_let_the_settle_go_on() {
    use nativeview_motion::{direct::DirectMotionEngine, spec::{self, MotionHybrid}};
    let config = |snap_points_x: Vec<f32>| spec::DragConfig {
        axis: spec::DragAxis::X,
        bounds: spec::DragBounds { min_x: 0.0, max_x: 300.0, min_y: 0.0, max_y: 0.0 },
        elastic: None,
        elastic_viewport: VP,
        momentum: Some(spec::DecaySpec { deceleration_per_ms: 0.998, stop_velocity_eps: 5.0, max_velocity: 10_000.0 }),
        spring: spec::SpringSpec { stiffness: 400.0, damping: 30.0, mass: 1.0, rest_displacement: 0.01, rest_velocity: 0.01 },
        snap_points_x,
        snap_points_y: Vec::new(),
    };
    let rest = |engine: &mut DirectMotionEngine| {
        let state = (0..20_000).map(|_| engine.drag_step(1.0 / 120.0)).find(|s| !s.settling);
        state.expect("never settled").x
    };
    for frames in 1..=24 {
        let mut engine = DirectMotionEngine::new();
        engine.drag_configure(config(vec![0.0, 300.0]), 0.0, 0.0);
        engine.drag_begin();
        engine.drag_update(160.0, 0.0);
        engine.drag_release(-900.0, 0.0);
        for _ in 0..frames {
            engine.drag_step(1.0 / 120.0);
        }
        // Two contacts, the first of which never reports its end.
        engine.drag_begin();
        engine.drag_begin();
        let released = engine.drag_release(0.0, 0.0);
        assert_eq!(released.target_x, 0.0, "after {frames} frames");
        assert_eq!(rest(&mut engine), 0.0, "after {frames} frames");
    }
    // A drag that such a contact interrupts still settles.
    let mut engine = DirectMotionEngine::new();
    engine.drag_configure(config(vec![0.0, 300.0]), 0.0, 0.0);
    engine.drag_begin();
    engine.drag_update(160.0, 0.0);
    engine.drag_begin();
    engine.drag_release(0.0, 0.0);
    assert_eq!(rest(&mut engine), 300.0);
    // A tap stops a fling.
    engine.drag_configure(config(Vec::new()), 0.0, 0.0);
    engine.drag_begin();
    engine.drag_update(20.0, 0.0);
    engine.drag_release(400.0, 0.0);
    let caught = engine.drag_step(1.0 / 60.0).x;
    engine.drag_begin();
    engine.drag_release(0.0, 0.0);
    assert!(caught > 20.0 && rest(&mut engine) == caught);
}
