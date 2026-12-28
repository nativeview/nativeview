//! Tests for `AngularDrag`: continuous ±π unwrapping, center dead-zone suppression, custom
//! pivots, bounded rubber-band overscroll & spring-back, unbounded multi-turn inertial coasting,
//! angular detents & detent-crossed events, `prefers-reduced-motion`, and `CountingAlloc`
//! zero-allocation guards.

use core::f32::consts::{FRAC_PI_2, PI, TAU};

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_TYPE_TOUCH, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_gestures::view::AngularDragModifier;
use nativeview_gestures::{
    AngularBounds, AngularDetents, AngularDrag, AngularDragConfig, AngularDragPhase,
    AngularDragSample, AngularPivot, wrap_angle_0_tau, wrap_angle_delta,
};
use nativeview_tables::tables::{Interaction, PointerCaptureMode, TouchAction};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};
use nativeview_view::{Node, ReactiveSurface};

fn pt(cx: f32, cy: f32, r: f32, theta: f32) -> (f32, f32) {
    let (s, c) = theta.sin_cos();
    (cx + r * c, cy + r * s)
}

#[test]
fn unwraps_seamlessly_across_plus_minus_pi_both_directions() {
    assert!((wrap_angle_delta(0.1) - 0.1).abs() < 1e-6);
    assert!((wrap_angle_delta(-0.1) + 0.1).abs() < 1e-6);
    // Crossing +π → -π clockwise.
    assert!((wrap_angle_delta(-3.0 - 3.0) - (TAU - 6.0)).abs() < 1e-5);
    // Crossing -π → +π counter-clockwise.
    assert!((wrap_angle_delta(3.0 - (-3.0)) + (TAU - 6.0)).abs() < 1e-5);
    assert_eq!(wrap_angle_0_tau(TAU), 0.0);
    assert_eq!(wrap_angle_0_tau(-0.0), 0.0);

    let mut drag = AngularDrag::new(AngularDragConfig::new().inertia(false));
    let (w, h) = (200.0, 200.0);
    let (cx, cy, r) = (100.0, 100.0, 60.0);

    // Sweep clockwise 2.5 full turns starting at 150° (crosses ±180° three times).
    let start_theta = 150.0_f32.to_radians();
    let (x0, y0) = pt(cx, cy, r, start_theta);
    drag.pointer_down(x0, y0, w, h, 0);

    let steps = 90;
    let total_sweep = 2.5 * TAU;
    for i in 1..=steps {
        let theta = start_theta + (i as f32 / steps as f32) * total_sweep;
        let (x, y) = pt(cx, cy, r, theta);
        let s = drag.pointer_move(x, y, w, h, i as u64 * 10);
        assert!(
            s.delta_rad > 0.0 && s.delta_rad < 0.3,
            "unexpected seam jump at step {i}: delta={}",
            s.delta_rad
        );
        assert!(s.wrapped_angle_rad >= 0.0 && s.wrapped_angle_rad < TAU);
        assert!((s.radius - r).abs() < 1e-3);
    }
    let s = drag.sample();
    assert!((s.angle_rad - total_sweep).abs() < 1e-3, "got {}", s.angle_rad);
    assert_eq!(s.turns, 2);
    assert!((s.wrapped_angle_rad - PI).abs() < 1e-3);

    // Sweep counter-clockwise 4.0 full turns (down to -1.5 turns).
    for i in 1..=144 {
        let theta = start_theta + total_sweep - (i as f32 / 144.0) * (4.0 * TAU);
        let (x, y) = pt(cx, cy, r, theta);
        let s = drag.pointer_move(x, y, w, h, 1000 + i as u64 * 10);
        assert!(s.delta_rad < 0.0 && s.delta_rad > -0.3);
    }
    let s = drag.sample();
    assert!((s.angle_rad + 1.5 * TAU).abs() < 1e-3, "got {}", s.angle_rad);
    assert_eq!(s.turns, -1);
    assert!((s.wrapped_angle_rad - PI).abs() < 1e-3);
}

#[test]
fn center_dead_zone_prevents_180_degree_flip_across_pivot() {
    let cfg = AngularDragConfig::new()
        .pivot(AngularPivot::Offset { x: 80.0, y: 120.0 })
        .min_radius(20.0)
        .inertia(false);
    let mut drag = AngularDrag::new(cfg);

    // Start at right of pivot (r = 50, angle = 0), drag straight through center to left (r = 50, angle = π).
    drag.pointer_down(130.0, 120.0, 200.0, 200.0, 0);
    let s1 = drag.pointer_move(110.0, 120.0, 200.0, 200.0, 16);
    assert!(!s1.in_dead_zone);
    assert!(s1.angle_rad.abs() < 1e-4);

    // Inside dead-zone near origin: angular noise is suppressed.
    for (i, (x, y)) in [(84.0, 122.0), (80.0, 120.0), (76.0, 118.0)].into_iter().enumerate() {
        let s = drag.pointer_move(x, y, 200.0, 200.0, 32 + i as u64 * 16);
        assert!(s.in_dead_zone, "expected dead-zone at ({x}, {y}), r={}", s.radius);
        assert_eq!(s.delta_rad, 0.0);
        assert!(s.angle_rad.abs() < 1e-4);
    }

    // Exit dead-zone on the opposite side: re-anchors without a 180-degree jump!
    let s_exit = drag.pointer_move(30.0, 120.0, 200.0, 200.0, 96);
    assert!(!s_exit.in_dead_zone);
    assert_eq!(s_exit.delta_rad, 0.0, "exiting dead-zone must not flip 180°");
    assert!(s_exit.angle_rad.abs() < 1e-4);

    // Subsequent circular motion tracks normally from the new anchor.
    let (x2, y2) = pt(80.0, 120.0, 50.0, PI + 0.2);
    let s_after = drag.pointer_move(x2, y2, 200.0, 200.0, 112);
    assert!((s_after.delta_rad - 0.2).abs() < 1e-3);
    assert!((s_after.angle_rad - 0.2).abs() < 1e-3);
}

#[test]
fn bounded_rubber_band_resists_overscroll_and_springs_back_on_release() {
    let min_rad = 0.0_f32;
    let max_rad = 1.5 * PI; // 270°
    let cfg = AngularDragConfig::new()
        .bounds(AngularBounds::bounded_apple(min_rad, max_rad))
        .detents(Some(AngularDetents::divisions(10, min_rad, max_rad - min_rad)));
    let mut drag = AngularDrag::with_angle(cfg, max_rad);

    // Drag 1.0 rad past max_rad.
    drag.pointer_down(160.0, 100.0, 200.0, 200.0, 0);
    for i in 1..=10 {
        let (x, y) = pt(100.0, 100.0, 60.0, i as f32 * 0.1);
        drag.pointer_move(x, y, 200.0, 200.0, i as u64 * 16);
    }
    let stretched = drag.sample();
    assert!(stretched.angle_rad > max_rad, "rubber-band should stretch past max");
    assert!(
        stretched.overscroll_rad > 0.0 && stretched.overscroll_rad < 0.45,
        "rubber-band overscroll must stay asymptotically below range: {}",
        stretched.overscroll_rad
    );
    assert!(
        stretched.overscroll_rad < 1.0,
        "rubber-band must damp raw overscroll: {}",
        stretched.overscroll_rad
    );

    // Release: enters Settling and springs cleanly back to max_rad.
    let rel = drag.pointer_up(176);
    assert_eq!(rel.phase, AngularDragPhase::Settling);
    assert!(rel.animating);

    for _ in 0..180 {
        let s = drag.step(1.0 / 60.0);
        if !s.animating {
            break;
        }
    }
    let rest = drag.sample();
    assert_eq!(rest.phase, AngularDragPhase::Idle);
    assert!(!rest.animating);
    assert!((rest.angle_rad - max_rad).abs() < 1e-3, "rest={}", rest.angle_rad);
    assert_eq!(rest.overscroll_rad, 0.0);
}

#[test]
fn unbounded_inertial_flick_coasts_crosses_detents_and_settles_on_detent() {
    let detents = AngularDetents::every_deg(15.0);
    let cfg = AngularDragConfig::new()
        .bounds(AngularBounds::unbounded())
        .detents(Some(detents))
        .inertia(true);
    let mut drag = AngularDrag::new(cfg);

    // Fast clockwise flick (~10 rad/s).
    drag.pointer_down(170.0, 100.0, 200.0, 200.0, 0);
    let mut crossed_during_drag = 0usize;
    for i in 1..=8 {
        let (x, y) = pt(100.0, 100.0, 70.0, i as f32 * 0.16);
        let s = drag.pointer_move(x, y, 200.0, 200.0, i as u64 * 16);
        if s.detent_crossed.is_some() {
            crossed_during_drag += 1;
        }
    }
    assert!(crossed_during_drag >= 3, "expected detent crossings during drag");
    let after_drag = drag.sample().angle_rad;
    assert!(drag.sample().velocity_rad_s > 5.0);

    let rel = drag.pointer_up(136);
    assert_eq!(rel.phase, AngularDragPhase::Coasting);
    assert!(rel.animating);

    let mut crossed_during_coast = 0usize;
    let mut saw_settling = false;
    for _ in 0..600 {
        let s = drag.step(1.0 / 60.0);
        if s.detent_crossed.is_some() {
            crossed_during_coast += 1;
        }
        if s.phase == AngularDragPhase::Settling {
            saw_settling = true;
        }
        if !s.animating {
            break;
        }
    }
    let final_s = drag.sample();
    assert_eq!(final_s.phase, AngularDragPhase::Idle);
    assert!(!final_s.animating);
    assert!(
        final_s.angle_rad > after_drag + 1.0,
        "expected inertial coasting past release angle"
    );
    assert!(crossed_during_coast >= 4, "expected detent crossings during coast");
    assert!(saw_settling, "expected spring settle phase onto final detent");

    let idx = final_s.detent_index.expect("detent index").raw();
    let expected = detents.angle_for(idx);
    assert!(
        (final_s.angle_rad - expected).abs() < 1e-3,
        "must rest exactly on detent {idx} ({expected}), got {}",
        final_s.angle_rad
    );
}

#[test]
fn reduced_motion_snaps_immediately_without_inertial_spin() {
    let detents = AngularDetents::every_deg(30.0);
    let cfg = AngularDragConfig::new()
        .bounds(AngularBounds::unbounded())
        .detents(Some(detents))
        .inertia(true)
        .reduced_motion(true);
    let mut drag = AngularDrag::new(cfg);

    drag.pointer_down(170.0, 100.0, 200.0, 200.0, 0);
    // Drag quickly to ~42° (nearest 30° detent is 30° = index 1, or 46° → 60° = index 2).
    for i in 1..=4 {
        let (x, y) = pt(100.0, 100.0, 70.0, (i as f32 * 11.5).to_radians());
        drag.pointer_move(x, y, 200.0, 200.0, i as u64 * 10);
    }
    let before_up = drag.sample().angle_rad;
    let rel = drag.pointer_up(45);
    assert_eq!(rel.phase, AngularDragPhase::Idle);
    assert!(!rel.animating);
    assert_eq!(rel.velocity_rad_s, 0.0);
    let expected = detents.angle_for(detents.index_for(before_up));
    assert!(
        (rel.angle_rad - expected).abs() < 1e-4,
        "reduced-motion must snap to nearest detent immediately without inertial coast"
    );
}

#[test]
fn pointer_move_and_inertia_stepping_are_zero_allocation() {
    assert_counts_only_this_thread();

    let cfg = AngularDragConfig::new()
        .bounds(AngularBounds::bounded_apple(-FRAC_PI_2, 2.0 * TAU))
        .detents(Some(AngularDetents::every_deg(15.0)))
        .inertia(true);
    let mut drag = AngularDrag::new(cfg);

    let ((), allocs) = count_allocs(|| {
        drag.pointer_down(170.0, 100.0, 200.0, 200.0, 0);
        for i in 1..=240u64 {
            let theta = (i as f32) * 0.09;
            let (x, y) = pt(100.0, 100.0, 70.0, theta);
            let _ = drag.pointer_move(x, y, 200.0, 200.0, i * 8);
        }
        let _ = drag.pointer_up(240 * 8 + 8);
        for _ in 0..300 {
            let s = drag.step(1.0 / 120.0);
            if !s.animating {
                break;
            }
        }
    });
    assert_eq!(allocs, 0, "AngularDrag hot path must perform zero heap allocations");
}

#[test]
fn view_modifier_sets_capture_touch_action_and_ticks_inertia() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let samples: Rc<RefCell<Vec<AngularDragSample>>> = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&samples);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let log = Rc::clone(&log);
        let cfg = AngularDragConfig::new()
            .bounds(AngularBounds::unbounded())
            .detents(Some(AngularDetents::every_deg(30.0)))
            .inertia(true);
        Node::new().test_id("angular-surface-node").with(
            AngularDragModifier::new(cfg, move |s| log.borrow_mut().push(s))
                .fallback_size(200.0, 200.0),
        )
    });

    let _ = surface.reconcile(nativeview_abi::FrameId(1));
    let node = surface.store().children(nativeview_abi::NodeId::ROOT)[0];
    let inter = surface
        .store()
        .try_row::<Interaction>(node)
        .expect("interaction row");
    assert_eq!(inter.touch_action(), TouchAction::NONE);
    assert_eq!(inter.capture_mode(), PointerCaptureMode::OnPrimaryDown);
    assert_eq!(surface.tick_demand(0), TickDemand::Idle);

    // Dispatch a fast flick around the center using TARGET_LOCAL_NORM.
    let mut batch = EventBatchBuf::with_capacity(16, 1024);
    let push_pt = |b: &mut EventBatchBuf, ev: InteractionEvent, ms: u64, theta: f32, buttons: u16| {
        let (s, c) = theta.sin_cos();
        let nx = 0.5 + 0.35 * c;
        let ny = 0.5 + 0.35 * s;
        b.push_pointer(PointerEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(ms * 1_000),
            event: ev,
            x: nx * 200.0,
            y: ny * 200.0,
            pointer_id: 1,
            buttons,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            primary: true,
            flags: EventFlags::TARGET_LOCAL_NORM,
            norm: Some((nx, ny)),
        });
    };

    push_pt(&mut batch, InteractionEvent::PointerDown, 10, 0.0, 1);
    for i in 1..=6u64 {
        push_pt(
            &mut batch,
            InteractionEvent::PointerMove,
            10 + i * 16,
            (i as f32) * 0.22,
            1,
        );
    }
    push_pt(&mut batch, InteractionEvent::PointerUp, 120, 6.0 * 0.22, 0);
    let _ = surface.dispatch_events(batch.as_validated());

    assert_eq!(
        surface.tick_demand(136),
        TickDemand::NextFrame,
        "coasting angular drag must demand frames"
    );

    let mut now = 136u64;
    for _ in 0..400 {
        let _ = surface.tick(now);
        now += 16;
        if surface.tick_demand(now) == TickDemand::Idle {
            break;
        }
    }
    assert_eq!(
        surface.tick_demand(now),
        TickDemand::Idle,
        "settled angular drag must return to Idle demand"
    );
    let last = *samples.borrow().last().expect("samples emitted");
    assert_eq!(last.phase, AngularDragPhase::Idle);
    assert!(last.angle_rad > 1.5, "expected coasting angle > 1.5 rad, got {}", last.angle_rad);
}
