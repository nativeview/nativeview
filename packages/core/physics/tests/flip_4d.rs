//! `FlipFlight4D` 4-axis shared-element flight and distortion-correction helper tests.

use nativeview_physics::{
    alpha_compensated_crossfade, compensated_border_radius, inverse_child_scale, FlipFlight4D,
    FlipTransform, HeroRect, SpringSpec,
};

const A: HeroRect = HeroRect::new(16.0, 40.0, 80.0, 80.0, 12.0);
const B: HeroRect = HeroRect::new(0.0, 0.0, 390.0, 260.0, 0.0);
const C: HeroRect = HeroRect::new(220.0, 520.0, 120.0, 120.0, 60.0);
const DT: f32 = 1.0 / 120.0;

fn center(r: HeroRect) -> (f32, f32) {
    (r.x + 0.5 * r.width, r.y + 0.5 * r.height)
}

fn assert_rect_near(a: HeroRect, b: HeroRect, tol: f32) {
    for (x, y) in [
        (a.x, b.x),
        (a.y, b.y),
        (a.width, b.width),
        (a.height, b.height),
        (a.border_radius, b.border_radius),
    ] {
        assert!((x - y).abs() <= tol, "{a:?} != {b:?}");
    }
}

fn run_to_rest(flight: &mut FlipFlight4D) -> u32 {
    let mut frames = 0;
    while !flight.is_settled() {
        flight.step(DT);
        frames += 1;
        assert!(frames < 10_000, "flight never settled");
    }
    frames
}

#[test]
fn launches_exactly_at_from_and_lands_as_identity_at_to() {
    let mut flight = FlipFlight4D::new(A, B, SpringSpec::snappy());
    let first = flight.sample();
    assert_rect_near(first.current_rect, A, 1e-4);
    assert_eq!(first.progress, 0.0);
    assert_eq!(first, FlipTransform::from_rects(A, B, 0.0));
    assert_eq!(flight.velocity(), [0.0; 4]);
    assert!(!flight.is_settled() && flight.is_forward());

    run_to_rest(&mut flight);
    let tf = flight.sample();
    assert!(tf.is_identity());
    assert_eq!(tf.progress, 1.0);
    assert_eq!(tf.current_rect, B);
    assert_eq!(flight.settle_duration_s(), 0.0);
}

#[test]
fn eval_at_matches_stepping_and_settles_at_its_duration() {
    for spec in [SpringSpec::bouncy(), SpringSpec::snappy(), SpringSpec::from_damping_ratio(2.0, 0.3)] {
        let mut flight = FlipFlight4D::new(A, B, spec);
        flight.step(0.05);
        flight.retarget_to(C);
        for t in [DT, 0.1, 0.33] {
            let mut stepped = flight;
            let tf = stepped.step(t);
            let (eval_tf, vel) = flight.eval_at(t);
            assert_eq!(eval_tf, tf);
            assert_eq!(vel, stepped.velocity());
        }
        let t_settle = flight.settle_duration_s();
        assert!(t_settle > 0.0 && t_settle <= 10.0);
        let (end, vel) = flight.eval_at(t_settle);
        assert_eq!(vel, [0.0; 4]);
        assert_eq!(end.current_rect, C);
        assert!(end.is_identity());
        // Not mutated.
        assert!(!flight.is_settled());
    }
}

#[test]
fn three_way_retarget_preserves_exact_velocity_and_curves_continuously() {
    let mut flight = FlipFlight4D::new(A, B, SpringSpec::snappy());
    for _ in 0..10 {
        flight.step(DT);
    }
    let before = flight.sample().current_rect;
    let vel = flight.velocity();
    assert!(vel.iter().all(|v| v.abs() > 1.0), "mid-flight velocity expected: {vel:?}");

    flight.retarget_to(C);
    assert_eq!(flight.velocity(), vel, "retarget must preserve live 4-axis velocity");
    assert_eq!(flight.to_rect(), C);
    // Position is untouched; only the transform base moves to the new layout box.
    assert_rect_near(flight.sample().current_rect, before, 1e-3);

    // The next frame continues from the same position and velocity: only the acceleration
    // changes (Taylor expansion `x + v dt + a dt^2 / 2` with the new target's spring force).
    let spec = SpringSpec::snappy();
    let (c_cx, c_cy) = center(C);
    let (cx0, cy0) = center(before);
    let (cx1, cy1) = center(flight.step(DT).current_rect);
    for (p0, p1, v, target) in [(cx0, cx1, vel[0], c_cx), (cy0, cy1, vel[1], c_cy)] {
        let accel = -(spec.stiffness * (p0 - target) + spec.damping * v) / spec.mass;
        let predicted = p0 + v * DT + 0.5 * accel * DT * DT;
        let curvature = (0.5 * accel * DT * DT).abs();
        assert!((p1 - predicted).abs() < 0.1 * curvature + 0.05, "{p1} vs {predicted}");
    }

    // Path toward C is curved by the carried momentum (it bulges away from the straight
    // retarget→C chord) while velocity changes continuously frame to frame.
    let (dx, dy) = (c_cx - cx0, c_cy - cy0);
    let chord = (dx * dx + dy * dy).sqrt();
    let mut max_bulge = 0.0_f32;
    let mut prev_vel = flight.velocity();
    for _ in 0..60 {
        let (px, py) = center(flight.step(DT).current_rect);
        max_bulge = max_bulge.max(((px - cx0) * dy - (py - cy0) * dx).abs() / chord);
        let v = flight.velocity();
        for axis in 0..2 {
            let (p, target) = if axis == 0 { (px, c_cx) } else { (py, c_cy) };
            let accel_bound = spec.stiffness * (p - target).abs() + spec.damping * prev_vel[axis].abs();
            assert!((v[axis] - prev_vel[axis]).abs() <= 2.0 * accel_bound * DT + 1e-3);
        }
        prev_vel = v;
    }
    assert!(max_bulge > 5.0, "retarget should curve, max bulge {max_bulge}");
    run_to_rest(&mut flight);
    assert_eq!(flight.sample().current_rect, C);
}

#[test]
fn reverse_preserves_velocity_and_lands_back_on_from() {
    let mut flight = FlipFlight4D::new(A, B, SpringSpec::snappy());
    for _ in 0..12 {
        flight.step(DT);
    }
    let vel = flight.velocity();
    flight.reverse();
    assert!(!flight.is_forward());
    assert_eq!(flight.velocity(), vel);
    run_to_rest(&mut flight);
    let tf = flight.sample();
    assert_eq!(tf.current_rect, A);
    assert_eq!(tf.progress, 0.0);
    assert_eq!(tf, FlipTransform::from_rects(A, B, 0.0));
    flight.reverse();
    assert!(flight.is_forward() && !flight.is_settled());
}

#[test]
fn shift_by_carries_the_flight_with_a_scrolling_container() {
    let mut flight = FlipFlight4D::new(A, B, SpringSpec::bouncy());
    for _ in 0..9 {
        flight.step(DT);
    }
    let before = flight.sample();
    let vel = flight.velocity();
    flight.shift_by(-35.0, 120.0);
    let after = flight.sample();
    assert_eq!(flight.velocity(), vel);
    assert!((after.current_rect.x - before.current_rect.x + 35.0).abs() < 1e-3);
    assert!((after.current_rect.y - before.current_rect.y - 120.0).abs() < 1e-3);
    // Endpoints and live pose move together, so the relative transform is unchanged.
    assert!((after.translate_x - before.translate_x).abs() < 1e-3);
    assert!((after.translate_y - before.translate_y).abs() < 1e-3);
    assert_eq!((after.scale_x, after.scale_y), (before.scale_x, before.scale_y));
    assert!((after.progress - before.progress).abs() < 1e-5);
    assert_eq!(flight.from_rect().x, A.x - 35.0);
    assert_eq!(flight.to_rect().y, B.y + 120.0);

    let snapshot = flight;
    flight.shift_by(f32::NAN, 1.0);
    flight.shift_by(1.0, f32::INFINITY);
    assert_eq!(flight, snapshot);

    run_to_rest(&mut flight);
    assert_rect_near(flight.sample().current_rect, flight.to_rect(), 1e-3);
}

#[test]
fn scrub_with_drag_then_release_hands_exact_finger_velocity_to_the_springs() {
    let spec = SpringSpec::snappy();
    let mut flight = FlipFlight4D::new(A, B, spec);
    let tf = flight.scrub(0.4, (30.0, -12.0));
    assert!(flight.is_scrubbing() && !flight.is_settled());
    assert_eq!(tf.progress, 0.4);
    let lerp = A.lerp(B, 0.4);
    let (cx, cy) = center(tf.current_rect);
    let (lx, ly) = center(lerp);
    assert!((cx - lx - 30.0).abs() < 1e-3 && (cy - ly + 12.0).abs() < 1e-3);
    assert!((tf.current_rect.width - lerp.width).abs() < 1e-3);

    // Scrubbing pauses integration and analytical evaluation.
    assert_eq!(flight.step(0.5), tf);
    assert_eq!(flight.eval_at(0.5), (tf, [0.0; 4]));
    assert_eq!(flight.settle_duration_s(), 0.0);
    // Progress clamps and NaN inputs sanitize.
    assert_eq!(flight.scrub(1.7, (f32::NAN, 0.0)).progress, 1.0);
    assert_eq!(flight.scrub(f32::NAN, (0.0, 0.0)).progress, 0.0);
    flight.scrub(0.4, (30.0, -12.0));

    // Retargeting mid-scrub re-poses against the new destination.
    flight.retarget_to(C);
    let (cx, _) = center(flight.sample().current_rect);
    assert!((cx - center(A.lerp(C, 0.4)).0 - 30.0).abs() < 1e-3);
    flight.retarget_to(B);

    let (gx, gy) = (center(B).0 - center(A).0, center(B).1 - center(A).1);
    let (vx, vy) = (900.0_f32, 400.0_f32);
    flight.release(vx, vy, true);
    assert!(!flight.is_scrubbing() && flight.is_forward());
    let rate = (vx * gx + vy * gy) / (gx * gx + gy * gy);
    let vel = flight.velocity();
    assert_eq!([vel[0], vel[1]], [vx, vy]);
    assert!((vel[2] - rate * (B.width - A.width)).abs() < 1e-2);
    assert!((vel[3] - rate * (B.height - A.height)).abs() < 1e-2);
    run_to_rest(&mut flight);
    assert_eq!(flight.sample().current_rect, B);

    // Cancelling the gesture flies back to `from`.
    let mut cancel = FlipFlight4D::new(A, B, spec);
    cancel.scrub(0.3, (0.0, 0.0));
    cancel.release(-500.0, f32::NAN, false);
    assert!(!cancel.is_forward());
    assert_eq!(cancel.velocity()[..2], [-500.0, 0.0]);
    run_to_rest(&mut cancel);
    assert_eq!(cancel.sample().current_rect, A);
}

#[test]
fn release_without_center_travel_gives_no_size_velocity() {
    // In-place resize (accordion): centers coincide, so finger velocity cannot map to progress.
    let from = HeroRect::new(100.0, 100.0, 40.0, 40.0, 4.0);
    let to = HeroRect::new(80.0, 80.0, 80.0, 80.0, 8.0);
    let mut flight = FlipFlight4D::new(from, to, SpringSpec::snappy());
    flight.scrub(0.5, (0.0, 0.0));
    flight.release(300.0, -200.0, true);
    assert_eq!(flight.velocity(), [300.0, -200.0, 0.0, 0.0]);
    run_to_rest(&mut flight);
    assert_eq!(flight.sample().current_rect, to);
}

#[test]
fn reduced_motion_snaps_every_transition() {
    let mut flight = FlipFlight4D::new(A, B, SpringSpec::bouncy()).with_reduced_motion(true);
    assert!(flight.is_settled());
    assert!(flight.sample().is_identity());
    flight.retarget_to(C);
    assert_eq!(flight.sample().current_rect, C);
    flight.reverse();
    assert_eq!(flight.sample().current_rect, A);
    flight.scrub(0.5, (10.0, 0.0));
    assert!(flight.is_scrubbing());
    flight.release(5000.0, 5000.0, true);
    assert_eq!(flight.velocity(), [0.0; 4]);
    assert_eq!(flight.sample().current_rect, C);
    assert!(flight.step(DT).is_identity());

    // Enabling reduced motion mid-flight snaps immediately.
    let mut mid = FlipFlight4D::new(A, B, SpringSpec::bouncy());
    mid.step(0.05);
    let mid = mid.with_reduced_motion(true);
    assert!(mid.is_settled() && mid.sample().is_identity());
}

#[test]
fn degenerate_rects_stay_finite() {
    let nan = HeroRect::new(f32::NAN, f32::INFINITY, f32::NAN, -5.0, f32::NEG_INFINITY);
    let zero = HeroRect::new(10.0, 10.0, 0.0, 0.0, 0.0);
    for (from, to) in [(nan, B), (A, nan), (zero, B), (A, zero), (zero, zero)] {
        let mut flight = FlipFlight4D::new(from, to, SpringSpec::snappy());
        for i in 0..400 {
            let tf = if i == 20 { flight.scrub(0.5, (1.0, 1.0)) } else { flight.step(DT) };
            if i == 20 {
                flight.release(100.0, 100.0, true);
            }
            for v in [tf.translate_x, tf.translate_y, tf.scale_x, tf.scale_y, tf.border_radius, tf.progress] {
                assert!(v.is_finite(), "{from:?} -> {to:?}: {tf:?}");
            }
            assert!(tf.scale_x > 0.0 && tf.scale_y > 0.0);
            let (eval_tf, vel) = flight.eval_at(0.07);
            assert!(eval_tf.translate_x.is_finite() && vel.iter().all(|v| v.is_finite()));
        }
        assert!(flight.is_settled());
    }
    // Identical endpoints: nothing to animate, progress reports the direction.
    let mut same = FlipFlight4D::new(A, A, SpringSpec::snappy());
    assert!(same.is_settled());
    assert_eq!(same.sample().progress, 1.0);
    same.reverse();
    assert_eq!(same.sample().progress, 0.0);
}

#[test]
fn inverse_child_scale_cancels_parent_distortion() {
    assert_eq!(inverse_child_scale(2.0, 0.5), (0.5, 2.0));
    assert_eq!(inverse_child_scale(1.0, 1.0), (1.0, 1.0));
    assert_eq!(inverse_child_scale(0.0, -3.0), (1.0 / 1e-3, 1.0 / 1e-3));
    assert_eq!(inverse_child_scale(f32::NAN, f32::INFINITY), (1.0, 1.0));
    for (sx, sy) in [(0.25_f32, 3.0_f32), (1.7, 0.9)] {
        let (ix, iy) = inverse_child_scale(sx, sy);
        assert!((sx * ix - 1.0).abs() < 1e-6 && (sy * iy - 1.0).abs() < 1e-6);
    }
}

#[test]
fn compensated_border_radius_renders_circular_corners_under_scale() {
    assert_eq!(compensated_border_radius(12.0, 2.0, 0.5), (6.0, 24.0));
    assert_eq!(compensated_border_radius(12.0, 1.0, 1.0), (12.0, 12.0));
    assert_eq!(compensated_border_radius(-4.0, 2.0, 2.0), (0.0, 0.0));
    assert_eq!(compensated_border_radius(f32::NAN, 2.0, 2.0), (0.0, 0.0));
    assert_eq!(compensated_border_radius(8.0, f32::NAN, 0.0), (8.0, 8.0 * (1.0 / 1e-3)));
    // After the parent scale is applied, both radii render as the requested circle.
    let flight = {
        let mut f = FlipFlight4D::new(A, B, SpringSpec::snappy());
        f.step(0.04);
        f
    };
    let tf = flight.sample();
    let (rx, ry) = compensated_border_radius(tf.border_radius, tf.scale_x, tf.scale_y);
    assert!((rx * tf.scale_x - tf.border_radius).abs() < 1e-3);
    assert!((ry * tf.scale_y - tf.border_radius).abs() < 1e-3);
}

#[test]
fn alpha_compensated_crossfade_never_dips_below_full_coverage() {
    assert_eq!(alpha_compensated_crossfade(0.0), (1.0, 0.0));
    assert_eq!(alpha_compensated_crossfade(0.25), (1.0, 0.5));
    assert_eq!(alpha_compensated_crossfade(0.5), (1.0, 1.0));
    assert_eq!(alpha_compensated_crossfade(0.75), (0.5, 1.0));
    assert_eq!(alpha_compensated_crossfade(1.0), (0.0, 1.0));
    assert_eq!(alpha_compensated_crossfade(-3.0), (1.0, 0.0));
    assert_eq!(alpha_compensated_crossfade(9.0), (0.0, 1.0));
    assert_eq!(alpha_compensated_crossfade(f32::NAN), (1.0, 0.0));
    let mut prev = alpha_compensated_crossfade(0.0);
    for k in 0..=1000 {
        let (src, dst) = alpha_compensated_crossfade(k as f32 / 1000.0);
        let coverage = 1.0 - (1.0 - src) * (1.0 - dst);
        assert!((coverage - 1.0).abs() < 1e-6, "coverage dipped to {coverage}");
        assert!(src <= prev.0 && dst >= prev.1, "must be monotone");
        prev = (src, dst);
    }
    // A naive linear cross-fade dips to 0.75 coverage at the midpoint.
    let naive = 1.0 - (1.0 - 0.5_f32) * (1.0 - 0.5);
    assert_eq!(naive, 0.75);
}

#[test]
fn progress_velocity_release_keeps_momentum_when_centers_coincide() {
    // Centered modal expansion / in-place resize: the centers coincide, so a center-projected
    // release would drop the whole gesture velocity.
    let from = HeroRect::new(100.0, 100.0, 40.0, 40.0, 4.0);
    let to = HeroRect::new(80.0, 80.0, 80.0, 80.0, 8.0);
    let mut flight = FlipFlight4D::new(from, to, SpringSpec::snappy());
    flight.scrub(0.5, (0.0, 0.0));
    flight.release_with_progress_velocity(2.0, true);
    assert!(flight.is_forward() && !flight.is_scrubbing());
    assert_eq!(flight.velocity(), [0.0, 0.0, 80.0, 80.0]);
    let mut coasting = FlipFlight4D::new(from, to, SpringSpec::snappy());
    coasting.scrub(0.5, (0.0, 0.0));
    coasting.release_with_progress_velocity(0.0, true);
    let (fast, slow) = (flight.step(DT), coasting.step(DT));
    assert!(fast.current_rect.width > slow.current_rect.width);
    assert!(fast.border_radius > slow.border_radius);
    assert_eq!(center(fast.current_rect), center(to));
    run_to_rest(&mut flight);
    assert_eq!(flight.sample().current_rect, to);

    // Cancelling swipe-back: negative progress rate flies back toward `from`.
    let mut cancel = FlipFlight4D::new(from, to, SpringSpec::snappy());
    cancel.scrub(0.5, (0.0, 0.0));
    cancel.release_with_progress_velocity(-1.5, false);
    assert!(!cancel.is_forward());
    assert_eq!(cancel.velocity(), [0.0, 0.0, -60.0, -60.0]);
    run_to_rest(&mut cancel);
    assert_eq!(cancel.sample().current_rect, from);

    // Progress velocity matches the finger velocity along a path with center travel.
    let mut along = FlipFlight4D::new(A, B, SpringSpec::snappy());
    along.scrub(0.4, (0.0, 0.0));
    along.release_with_progress_velocity(2.0, true);
    let (ca, cb) = (center(A), center(B));
    let expected = [2.0 * (cb.0 - ca.0), 2.0 * (cb.1 - ca.1), 2.0 * (B.width - A.width), 2.0 * (B.height - A.height)];
    for (v, e) in along.velocity().into_iter().zip(expected) {
        assert!((v - e).abs() <= 1e-3 * e.abs().max(1.0), "{v} vs {e}");
    }

    // Non-finite rates release with zero velocity.
    let mut nan = FlipFlight4D::new(from, to, SpringSpec::snappy());
    nan.scrub(0.5, (0.0, 0.0));
    nan.release_with_progress_velocity(f32::NAN, true);
    assert_eq!(nan.velocity(), [0.0; 4]);
}

#[test]
fn radius_only_morph_reports_progress_and_keeps_release_momentum() {
    let from = HeroRect::new(10.0, 20.0, 100.0, 100.0, 0.0);
    let to = HeroRect::new(10.0, 20.0, 100.0, 100.0, 50.0);
    let mut flight = FlipFlight4D::new(from, to, SpringSpec::snappy());
    assert!(!flight.is_settled());
    assert_eq!(flight.sample().progress, 0.0);
    flight.scrub(0.5, (0.0, 0.0));
    assert_eq!(flight.sample().border_radius, 25.0);
    flight.release_with_progress_velocity(0.0, true);
    // Unscrubbed progress follows the radius ratio instead of jumping to `1.0`.
    assert_eq!(flight.sample().progress, 0.5);

    let mut fast = FlipFlight4D::new(from, to, SpringSpec::snappy());
    fast.scrub(0.5, (0.0, 0.0));
    fast.release_with_progress_velocity(3.0, true);
    let (moving, coasting) = (fast.step(DT), flight.step(DT));
    assert!(moving.border_radius > coasting.border_radius, "{moving:?} vs {coasting:?}");
    assert!((moving.progress - moving.border_radius / 50.0).abs() < 1e-6);
    run_to_rest(&mut fast);
    assert_eq!(fast.sample().border_radius, 50.0);
    assert_eq!(fast.sample().progress, 1.0);
}

#[test]
fn reduced_motion_eval_at_matches_step_while_scrubbing() {
    let mut flight = FlipFlight4D::new(A, B, SpringSpec::bouncy()).with_reduced_motion(true);
    let scrubbed = flight.scrub(0.5, (10.0, 0.0));
    assert!(!scrubbed.is_identity());
    let (evaluated, velocity) = flight.eval_at(0.25);
    assert_eq!(velocity, [0.0; 4]);
    assert!(evaluated.is_identity());
    assert_eq!(evaluated, flight.step(DT));

    flight.reverse();
    flight.scrub(0.3, (0.0, 0.0));
    let (evaluated, _) = flight.eval_at(0.0);
    assert_eq!(evaluated.current_rect, A);
    assert_eq!(evaluated, flight.step(DT));

    flight.release_with_progress_velocity(4.0, true);
    assert_eq!(flight.velocity(), [0.0; 4]);
    assert!(flight.sample().is_identity());
}
