//! Comprehensive TDD tests for [`TargetFlightPool`], [`TargetFlightSpec`], [`FlightLaunch`],
//! [`FlightPoint`], [`use_target_flight`], and [`target_flight_overlay`].

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_motion::value::{provide_motion_values, MotionChannel};
use nativeview_motion::{
    target_flight_overlay, use_target_flight, FlightLaunch, FlightPoint, MotionPreference,
    MotionValues, TargetFlightPool, TargetFlightSpec,
};
use nativeview_tables::tables::{Accessibility, Interaction, PointerEvents, Visual};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface};

const MS: f32 = 0.001;

fn advance(values: MotionValues, now_ms: &mut u32, to_ms: u32) {
    while *now_ms < to_ms {
        values.tick(MS);
        *now_ms += 1;
    }
}

#[track_caller]
fn approx(actual: f32, expected: f32, tol: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{label}: actual={actual} expected={expected} (tol={tol})"
    );
}

#[test]
fn pop_overshoot_apex_hover_curved_arc_landing_and_idle() {
    let values = MotionValues::new();
    let spec = TargetFlightSpec::pop_and_fly();
    let pool = TargetFlightPool::new(values, 4, spec);
    assert_eq!(pool.capacity(), 4);
    assert_eq!(spec.landing_ms(), 715);
    assert_eq!(spec.total_ms(), 770);

    // Resting state: hidden and 0 Hz idle.
    for slot in pool.slots() {
        assert_eq!(slot.opacity.get(), 0.0);
        assert_eq!(slot.scale.get(), 0.0);
        assert_eq!(slot.rotate.get(), 0.0);
    }
    assert!(!values.tick(MS), "fresh pool must idle at 0 Hz");

    let origin = FlightPoint::new(120.0, 260.0);
    let target = FlightPoint::new(340.0, 420.0);
    let arrived = Arc::new(AtomicI32::new(-1));
    let arrived_at = Arc::new(AtomicU32::new(0));
    let clock_ms = Arc::new(AtomicU32::new(0));
    let (a_flag, a_at, clk) = (Arc::clone(&arrived), Arc::clone(&arrived_at), Arc::clone(&clock_ms));

    let id = pool.launch_with_on_arrive(
        FlightLaunch::new(origin, target).with_tilt_deg(-16.0),
        move |finished| {
            a_flag.store(if finished { 1 } else { 0 }, Ordering::SeqCst);
            a_at.store(clk.load(Ordering::SeqCst), Ordering::SeqCst);
        },
    );
    assert_eq!(id, 1);

    let slot = pool.slots()[0];
    let pop_rise_ms = ((spec.pop_ms.raw() as f32) * 0.65).round() as u32; // 163ms
    let apex_y = origin.y - spec.lift_px; // 224.0

    let mut now = 0u32;
    let step_to = |now: &mut u32, to: u32| {
        while *now < to {
            *now += 1;
            clock_ms.store(*now, Ordering::SeqCst);
            values.tick(MS);
        }
    };

    // 1. Fade-in complete by `fade_in_ms` (45ms).
    step_to(&mut now, spec.fade_in_ms.raw());
    approx(slot.opacity.get(), 1.0, 1e-3, "opacity after fade_in_ms");
    assert!(slot.scale.get() > spec.initial_scale, "scale grows during pop");

    // 2. Overshoot peak at `pop_rise_ms` (~65% of pop_ms).
    step_to(&mut now, pop_rise_ms);
    approx(slot.scale.get(), spec.overshoot_scale, 0.015, "scale overshoot peak");
    approx(slot.rotate.get(), -16.0 * 1.12, 0.25, "rotate overshoot peak");
    approx(slot.x.get(), origin.x, 1e-3, "x still at origin during pop");

    // 3. Settled apex at `pop_ms` (250ms), holding during hover (`250..345ms`).
    step_to(&mut now, spec.pop_ms.raw());
    approx(slot.x.get(), origin.x, 1e-3, "x at apex");
    approx(slot.y.get(), apex_y, 0.1, "y lifted by lift_px at apex");
    approx(slot.scale.get(), spec.peak_scale, 0.01, "scale settled to peak_scale");
    approx(slot.rotate.get(), -16.0, 0.1, "rotate settled to tilt");

    // Mid-hover (300ms): holds steady at apex.
    step_to(&mut now, spec.pop_ms.raw() + spec.hover_ms.raw() / 2);
    approx(slot.x.get(), origin.x, 1e-3, "x holds during hover");
    approx(slot.y.get(), apex_y, 0.1, "y holds during hover");
    approx(slot.scale.get(), spec.peak_scale, 0.01, "scale holds during hover");
    approx(slot.opacity.get(), 1.0, 1e-3, "opacity holds during hover");

    // 4. Mid-flight (50% through flight_ms): curved upward arc above chord!
    let mid_flight_ms = spec.pop_ms.raw() + spec.hover_ms.raw() + spec.flight_ms.raw() / 2;
    step_to(&mut now, mid_flight_ms);
    let mid_x = slot.x.get();
    let mid_y = slot.y.get();
    // Chord y at `mid_x`: linear interpolation from `(origin.x, apex_y)` to `(target.x, target.y)`.
    let frac_x = (mid_x - origin.x) / (target.x - origin.x);
    let chord_y = apex_y + (target.y - apex_y) * frac_x;
    assert!(
        mid_y < chord_y - 8.0,
        "down-right flight must curve upward above chord: mid=({mid_x}, {mid_y}), chord_y={chord_y}"
    );
    assert_eq!(arrived.load(Ordering::SeqCst), -1, "on_arrive must not fire mid-flight");

    // Just before landing (714ms): still not arrived.
    step_to(&mut now, spec.landing_ms() - 1);
    assert_eq!(arrived.load(Ordering::SeqCst), -1, "on_arrive must not fire before landing_ms");

    // 5. Exact landing millisecond (715ms; +1ms slack for 715×0.001_f32 rounding): target coords,
    // end_scale, 0° upright, on_arrive(true)!
    step_to(&mut now, spec.landing_ms() + 1);
    approx(slot.x.get(), target.x, 0.05, "x at landing");
    approx(slot.y.get(), target.y, 0.05, "y at landing");
    approx(slot.scale.get(), spec.end_scale, 0.01, "scale at landing");
    approx(slot.rotate.get(), 0.0, 0.05, "rotate dead-upright at landing");
    assert_eq!(arrived.load(Ordering::SeqCst), 1, "on_arrive(true) fires at landing_ms");
    let got_at = arrived_at.load(Ordering::SeqCst);
    assert!(
        (spec.landing_ms()..=spec.landing_ms() + 1).contains(&got_at),
        "expected arrival at {}..={}, got {got_at}",
        spec.landing_ms(),
        spec.landing_ms() + 1
    );

    // 6. Arrival dissolve finishes at `total_ms` (770ms; +1ms f32 slack) and returns to 0 Hz idle.
    step_to(&mut now, spec.total_ms() + 1);
    approx(slot.opacity.get(), 0.0, 1e-3, "opacity faded out at total_ms");
    assert!(!values.tick(MS), "pool must return to 0 Hz idle after total_ms");
}

#[test]
fn curved_arc_deflects_across_all_four_quadrants_vertical_bow_and_straight_zero_bend() {
    let spec = TargetFlightSpec::pop_and_fly();
    let mid_flight_ms = spec.pop_ms.raw() + spec.hover_ms.raw() + spec.flight_ms.raw() / 2;
    let origin = FlightPoint::new(200.0, 260.0);
    let apex_y = origin.y - spec.lift_px;

    // All 4 diagonal quadrants bow upward above the chord (`mid_y < chord_y`).
    let quadrants = [
        ("down-right", FlightPoint::new(380.0, 420.0)),
        ("down-left", FlightPoint::new(40.0, 420.0)),
        ("up-right", FlightPoint::new(380.0, 60.0)),
        ("up-left", FlightPoint::new(40.0, 60.0)),
    ];
    for (name, target) in quadrants {
        let values = MotionValues::new();
        let pool = TargetFlightPool::new(values, 1, spec);
        pool.launch(FlightLaunch::new(origin, target));
        let mut now = 0;
        advance(values, &mut now, mid_flight_ms);
        let slot = pool.slots()[0];
        let (mx, my) = (slot.x.get(), slot.y.get());
        let frac_x = (mx - origin.x) / (target.x - origin.x);
        let chord_y = apex_y + (target.y - apex_y) * frac_x;
        assert!(
            my < chord_y - 6.0,
            "{name}: midpoint ({mx}, {my}) must bow upward above chord_y={chord_y}"
        );
        advance(values, &mut now, spec.landing_ms());
        approx(slot.x.get(), target.x, 0.05, &format!("{name} x landing"));
        approx(slot.y.get(), target.y, 0.05, &format!("{name} y landing"));
    }

    // Near-vertical flight bows horizontally to the side opposite initial tilt.
    for (tilt, expect_positive_bow) in [(-15.0_f32, true), (15.0_f32, false)] {
        let values = MotionValues::new();
        let pool = TargetFlightPool::new(values, 1, spec);
        let target = FlightPoint::new(origin.x + 4.0, origin.y + 200.0);
        pool.launch(FlightLaunch::new(origin, target).with_tilt_deg(tilt));
        let mut now = 0;
        advance(values, &mut now, mid_flight_ms);
        let slot = pool.slots()[0];
        let bow_delta = slot.x.get() - origin.x;
        if expect_positive_bow {
            assert!(bow_delta > 10.0, "negative tilt must bow +x: delta={bow_delta}");
        } else {
            assert!(bow_delta < -10.0, "positive tilt must bow -x: delta={bow_delta}");
        }
        advance(values, &mut now, spec.landing_ms());
        approx(slot.x.get(), target.x, 0.05, "vertical bow lands at exact target.x");
        approx(slot.y.get(), target.y, 0.05, "vertical bow lands at exact target.y");
    }

    // Zero `arc_bend` produces a straight line (zero chord deflection).
    let straight_spec = spec.with_arc_bend(0.0);
    let values = MotionValues::new();
    let pool = TargetFlightPool::new(values, 1, straight_spec);
    let target = FlightPoint::new(380.0, 420.0);
    pool.launch(FlightLaunch::new(origin, target));
    let mut now = 0;
    advance(values, &mut now, mid_flight_ms);
    let slot = pool.slots()[0];
    let frac_x = (slot.x.get() - origin.x) / (target.x - origin.x);
    let chord_y = apex_y + (target.y - apex_y) * frac_x;
    approx(slot.y.get(), chord_y, 0.25, "arc_bend=0 follows straight chord");
}

#[test]
fn rapid_wraparound_reset_and_dispose_fire_cancelled_arrival_callbacks() {
    let values = MotionValues::new();
    let spec = TargetFlightSpec::pop_and_fly();
    let pool = TargetFlightPool::new(values, 2, spec);

    let first_result = Arc::new(AtomicI32::new(-1));
    let second_result = Arc::new(AtomicI32::new(-1));
    let third_result = Arc::new(AtomicI32::new(-1));

    let r1 = Arc::clone(&first_result);
    let r2 = Arc::clone(&second_result);
    let r3 = Arc::clone(&third_result);

    let launch = FlightLaunch::new(FlightPoint::new(50.0, 100.0), FlightPoint::new(300.0, 300.0));
    assert_eq!(pool.launch_with_on_arrive(launch, move |ok| { r1.store(i32::from(ok), Ordering::SeqCst); }), 1);
    assert_eq!(pool.launch_with_on_arrive(launch, move |ok| { r2.store(i32::from(ok), Ordering::SeqCst); }), 2);

    let mut now = 0;
    advance(values, &mut now, 100);
    assert_eq!(first_result.load(Ordering::SeqCst), -1);
    assert_eq!(second_result.load(Ordering::SeqCst), -1);

    // 3rd launch wraps onto slot 0, preempting flight 1 -> on_arrive(false)!
    assert_eq!(pool.launch_with_on_arrive(launch, move |ok| { r3.store(i32::from(ok), Ordering::SeqCst); }), 3);
    assert_eq!(first_result.load(Ordering::SeqCst), 0, "preempted slot fires on_arrive(false)");
    assert_eq!(second_result.load(Ordering::SeqCst), -1, "slot 1 remains in flight");

    // `reset()` cancels remaining flights with `on_arrive(false)` and hides everything at 0 Hz idle.
    pool.reset();
    assert_eq!(second_result.load(Ordering::SeqCst), 0, "reset fires on_arrive(false) on slot 1");
    assert_eq!(third_result.load(Ordering::SeqCst), 0, "reset fires on_arrive(false) on slot 0");
    for slot in pool.slots() {
        assert_eq!(slot.opacity.get(), 0.0);
        assert_eq!(slot.scale.get(), 0.0);
        assert_eq!(slot.rotate.get(), 0.0);
    }
    assert!(!values.tick(MS), "reset leaves pool at 0 Hz idle");

    // `dispose()` cancels an in-flight callback with `false`.
    let fourth_result = Arc::new(AtomicI32::new(-1));
    let r4 = Arc::clone(&fourth_result);
    pool.launch_with_on_arrive(launch, move |ok| {
        r4.store(i32::from(ok), Ordering::SeqCst);
    });
    pool.dispose();
    assert_eq!(fourth_result.load(Ordering::SeqCst), 0, "dispose fires on_arrive(false)");
}

#[test]
fn sequential_launches_alternate_tilt_signs_within_spec_range() {
    let values = MotionValues::new();
    let spec = TargetFlightSpec::pop_and_fly().with_tilt_range_deg(11.0, 20.0);
    let pool = TargetFlightPool::new(values, 8, spec);
    let launch = FlightLaunch::new(FlightPoint::new(100.0, 200.0), FlightPoint::new(300.0, 350.0));

    let mut tilts = Vec::new();
    for i in 0..8 {
        pool.launch(launch);
        let mut now = 0;
        advance(values, &mut now, spec.pop_ms.raw());
        let angle = pool.slots()[i].rotate.get();
        tilts.push(angle);
        pool.reset();
    }

    for (i, &angle) in tilts.iter().enumerate() {
        let abs = angle.abs();
        assert!(
            (spec.tilt_min_deg - 0.15..=spec.tilt_max_deg + 0.15).contains(&abs),
            "launch {i}: tilt {angle} outside [{}, {}]",
            spec.tilt_min_deg,
            spec.tilt_max_deg
        );
        if i > 0 {
            assert_ne!(
                angle.is_sign_positive(),
                tilts[i - 1].is_sign_positive(),
                "launch {i} ({angle}) must alternate sign from previous ({})",
                tilts[i - 1]
            );
        }
    }
}

#[test]
fn slow_mo_time_scale_scales_flight_and_arrival_proportionally() {
    let values = MotionValues::new();
    values.set_time_scale(0.25);
    let spec = TargetFlightSpec::pop_and_fly();
    let pool = TargetFlightPool::new(values, 2, spec);

    let arrived = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&arrived);
    let target = FlightPoint::new(320.0, 440.0);
    pool.launch_with_on_arrive(
        FlightLaunch::new(FlightPoint::new(80.0, 200.0), target),
        move |ok| flag.store(ok, Ordering::SeqCst),
    );

    let mut now = 0u32;
    // At normal `landing_ms` (715ms), we are only 25% of the way through (178.75ms effective).
    advance(values, &mut now, spec.landing_ms());
    assert!(!arrived.load(Ordering::SeqCst), "0.25x slow-mo must not arrive at 1x landing_ms");

    // Just before 4x landing_ms (2856ms): still not arrived.
    advance(values, &mut now, spec.landing_ms() * 4 - 4);
    assert!(!arrived.load(Ordering::SeqCst), "0.25x slow-mo must not arrive early");

    // At 4x landing_ms (+2ms margin for float accumulation): arrived at exact target!
    advance(values, &mut now, spec.landing_ms() * 4 + 2);
    assert!(arrived.load(Ordering::SeqCst), "0.25x slow-mo arrives at 4x landing_ms");
    approx(pool.slots()[0].x.get(), target.x, 0.1, "slow-mo x target");
    approx(pool.slots()[0].y.get(), target.y, 0.1, "slow-mo y target");

    // Settles to 0 Hz idle by 4x total_ms (+4ms margin).
    advance(values, &mut now, spec.total_ms() * 4 + 4);
    approx(pool.slots()[0].opacity.get(), 0.0, 1e-3, "slow-mo opacity faded out");
    assert!(!values.tick(MS), "slow-mo returns to 0 Hz idle");
}

#[test]
fn reduced_motion_via_preference_and_override_blooms_in_place_and_fires_on_arrive() {
    for via_arena_pref in [true, false] {
        let values = MotionValues::new();
        if via_arena_pref {
            values.set_preference(MotionPreference::Reduce);
        }
        let spec = TargetFlightSpec::pop_and_fly();
        let pool = TargetFlightPool::new(values, 2, spec);
        let origin = FlightPoint::new(150.0, 240.0);
        let target = FlightPoint::new(360.0, 480.0);

        let arrived = Arc::new(AtomicI32::new(-1));
        let flag = Arc::clone(&arrived);
        let mut launch = FlightLaunch::new(origin, target);
        if !via_arena_pref {
            launch = launch.with_reduced_motion(true);
        }
        pool.launch_with_on_arrive(launch, move |ok| {
            flag.store(i32::from(ok), Ordering::SeqCst);
        });

        let slot = pool.slots()[0];
        let mut now = 0u32;
        let expected_fade_in =
            (spec.reduced_motion_ms.raw() / 4).max(40).min(spec.reduced_motion_ms.raw());

        // Mid-fade-in: stays strictly at origin, zero rotation, opacity rising.
        advance(values, &mut now, expected_fade_in / 2);
        approx(slot.x.get(), origin.x, 1e-3, "reduced x stays at origin");
        approx(slot.y.get(), origin.y, 1e-3, "reduced y stays at origin");
        approx(slot.rotate.get(), 0.0, 1e-3, "reduced rotate stays 0");
        assert!(slot.opacity.get() > 0.2, "reduced opacity blooms visibly");

        // At fade_in completion: on_arrive(true) has fired promptly, opacity at ~0.92.
        advance(values, &mut now, expected_fade_in + 1);
        assert_eq!(
            arrived.load(Ordering::SeqCst),
            1,
            "via_arena_pref={via_arena_pref}: on_arrive(true) fires cleanly"
        );
        approx(slot.opacity.get(), 0.92, 0.02, "reduced bloom peak opacity");
        approx(slot.x.get(), origin.x, 1e-3, "reduced x never translates to target");
        approx(slot.y.get(), origin.y, 1e-3, "reduced y never translates to target");

        // At reduced_motion_ms: fades cleanly to 0.0 and idles at 0 Hz.
        advance(values, &mut now, spec.reduced_motion_ms.raw() + 1);
        approx(slot.opacity.get(), 0.0, 1e-3, "reduced opacity fades out");
        assert!(!values.tick(MS), "reduced motion returns to 0 Hz idle");
    }
}

#[test]
fn from_surface_rects_and_degenerate_inputs_sanitize_cleanly() {
    // 1. Surface rect conversion.
    let launch = FlightLaunch::from_surface_rects(
        FlightPoint::new(180.0, 320.0),
        (20.0, 40.0, 400.0, 700.0),
        (340.0, 500.0, 44.0, 44.0),
    );
    assert_eq!(launch.origin, FlightPoint::new(160.0, 280.0));
    assert_eq!(launch.target, FlightPoint::new(342.0, 482.0));

    // Zero overlay & zero target rects sanitize without NaN.
    let zero_launch = FlightLaunch::from_surface_rects(
        FlightPoint::new(f32::NAN, f32::INFINITY),
        (f32::NEG_INFINITY, f32::NAN, 0.0, -10.0),
        (10.0, 20.0, 0.0, 0.0),
    );
    assert!(zero_launch.origin.is_finite());
    assert!(zero_launch.target.is_finite());
    assert_eq!(zero_launch.origin, FlightPoint::new(0.0, 0.0));
    assert_eq!(zero_launch.target, FlightPoint::new(10.0, 20.0));

    // 2. Capacity clamping (`0 -> 1`, `99 -> 32`).
    let values = MotionValues::new();
    assert_eq!(TargetFlightPool::new(values, 0, TargetFlightSpec::default()).capacity(), 1);
    assert_eq!(TargetFlightPool::new(values, 99, TargetFlightSpec::default()).capacity(), 32);

    // 3. NaN/Inf spec + zero durations never panic or leave NaN values, and fire `on_arrive(true)`.
    let bad_spec = TargetFlightSpec {
        initial_scale: f32::NAN,
        peak_scale: f32::INFINITY,
        overshoot_scale: -3.0,
        end_scale: f32::NEG_INFINITY,
        lift_px: f32::NAN,
        pop_ms: nativeview_abi::DurationMs::ZERO,
        hover_ms: nativeview_abi::DurationMs::ZERO,
        flight_ms: nativeview_abi::DurationMs::ZERO,
        fade_in_ms: nativeview_abi::DurationMs::ZERO,
        arrival_fade_ms: nativeview_abi::DurationMs::ZERO,
        arc_bend: f32::INFINITY,
        tilt_min_deg: f32::NAN,
        tilt_max_deg: -5.0,
        reduced_motion_ms: nativeview_abi::DurationMs::ZERO,
    };
    let pool = TargetFlightPool::new(values, 1, bad_spec);
    let arrived = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&arrived);
    pool.launch_with_on_arrive(
        FlightLaunch::new(FlightPoint::new(f32::NAN, 10.0), FlightPoint::new(20.0, f32::INFINITY))
            .with_tilt_deg(f32::NAN)
            .with_end_scale(f32::NAN),
        move |ok| flag.store(ok, Ordering::SeqCst),
    );
    assert!(arrived.load(Ordering::SeqCst), "zero-duration launch fires on_arrive(true)");
    let slot = pool.slots()[0];
    assert!(slot.x.get().is_finite());
    assert!(slot.y.get().is_finite());
    assert!(slot.scale.get().is_finite());
    assert!(slot.rotate.get().is_finite());
    assert!(slot.opacity.get().is_finite());
    assert!(!values.tick(MS), "zero-duration flight settles immediately to 0 Hz");
}

#[test]
fn view_hook_and_overlay_mount_hidden_slots_without_rerenders_and_dispose_on_unmount() {
    let values = MotionValues::new();
    let renders = Rc::new(Cell::new(0u32));
    let slot_renders = Rc::new(Cell::new(0u32));
    let captured_pool = Rc::new(std::cell::RefCell::new(None::<TargetFlightPool>));

    let (r, sr, cp) = (Rc::clone(&renders), Rc::clone(&slot_renders), Rc::clone(&captured_pool));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_motion_values(values);
        r.set(r.get() + 1);
        let pool = use_target_flight(5, TargetFlightSpec::pop_and_fly());
        *cp.borrow_mut() = Some(pool.clone());
        let sr = Rc::clone(&sr);
        target_flight_overlay(&pool, 96.0, 96.0, move |_idx| {
            sr.set(sr.get() + 1);
            Node::new().into_any_view()
        })
    });

    let _ = surface.reconcile(FrameId(1));
    assert_eq!(renders.get(), 1);
    assert_eq!(slot_renders.get(), 5, "render_item invoked once per slot");

    let overlay_node = surface.store().children(NodeId::ROOT)[0];
    let overlay_a11y = surface.store().try_row::<Accessibility>(overlay_node).expect("overlay a11y");
    assert!(overlay_a11y.hidden(), "overlay must be aria-hidden");
    let overlay_inter = surface.store().try_row::<Interaction>(overlay_node).expect("overlay interaction");
    assert_eq!(overlay_inter.pointer_events(), Some(PointerEvents::None));

    let slot_nodes = surface.store().children(overlay_node);
    assert_eq!(slot_nodes.len(), 5, "overlay mounts one wrapper node per slot");
    for &node in slot_nodes {
        let vis = surface.store().try_row::<Visual>(node).expect("slot visual row");
        assert_eq!(
            vis.opacity(),
            0.0,
            "mounted slot must default to opacity 0.0 for SSR and pre-hydration frames"
        );
        let channels: Vec<MotionChannel> = values.with_arena_ref(|a| {
            a.bindings_of(node).iter().map(|b| b.channel).collect()
        });
        assert!(channels.contains(&MotionChannel::TranslateX));
        assert!(channels.contains(&MotionChannel::TranslateY));
        assert!(channels.contains(&MotionChannel::ScaleX));
        assert!(channels.contains(&MotionChannel::ScaleY));
        assert!(channels.contains(&MotionChannel::RotateDeg));
        assert!(channels.contains(&MotionChannel::Opacity));
    }

    // Launching and stepping a flight never triggers component re-renders.
    let pool = captured_pool.borrow().clone().expect("pool");
    pool.launch(FlightLaunch::new(FlightPoint::new(60.0, 120.0), FlightPoint::new(300.0, 320.0)));
    while values.tick(1.0 / 120.0) {}
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(renders.get(), 1, "launching flights never re-renders the host component");
    assert_eq!(slot_renders.get(), 5, "launching flights never re-renders slot children");

    // Unmounting disposes every slot's MotionValues and clears all arena bindings.
    drop(surface);
    for slot in pool.slots() {
        assert!(!slot.x.is_live(), "slot.x disposed on unmount");
        assert!(!slot.y.is_live(), "slot.y disposed on unmount");
        assert!(!slot.scale.is_live(), "slot.scale disposed on unmount");
        assert!(!slot.rotate.is_live(), "slot.rotate disposed on unmount");
        assert!(!slot.opacity.is_live(), "slot.opacity disposed on unmount");
    }
    assert!(
        values.with_arena_ref(|a| a.bindings().is_empty()),
        "all overlay bindings removed on unmount"
    );
}
