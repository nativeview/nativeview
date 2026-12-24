use nativeview_abi::{NodeId, TimestampUs};

use super::{CoreRecognizer as R, GestureArenas, MemberState, PointerArena};
use crate::ext::frame::TickDemand;
use crate::tracker::{PointerKey, PointerType};

const TOUCH: PointerKey = PointerKey::new(PointerType::Touch, 7);
const HIT: NodeId = NodeId::new(5, 0);
const LIST: NodeId = NodeId::new(3, 0);
const MENU: NodeId = NodeId::new(4, 0);
const SLOP: f32 = 8.0;

const fn ts(ms: u64) -> TimestampUs {
    TimestampUs(ms * 1_000)
}

fn arena<'a>(arenas: &'a mut GestureArenas, members: &[(R, NodeId, usize)], pan: (bool, bool)) -> &'a mut PointerArena {
    let a = arenas.begin(TOUCH, [100.0, 100.0], ts(0), SLOP, pan).expect("a free arena");
    for &(kind, node, rank) in members {
        a.add(kind, node, rank);
    }
    a
}

#[test]
fn members_sort_innermost_first_and_dedupe_kinds() {
    let mut arenas = GestureArenas::default();
    let a = arena(&mut arenas, &[(R::ScrollDrag, LIST, 2), (R::Tap, HIT, 0), (R::ContextMenu, MENU, 1), (R::Tap, LIST, 2)], (true, true));
    let kinds: Vec<_> = a.members().iter().map(|m| m.kind).collect();
    assert_eq!(kinds, [R::Tap, R::ContextMenu, R::ScrollDrag]);
}

#[test]
fn sole_member_wins_at_close() {
    let mut arenas = GestureArenas::default();
    let a = arena(&mut arenas, &[(R::Tap, HIT, 0)], (true, true));
    assert_eq!(a.close().won.map(|m| m.kind), Some(R::Tap));
    // Post-accept slop: the won tap still stops being a tap.
    let d = a.on_move([100.0, 120.0], ts(16), |_, _| unreachable!("no scroll member"));
    assert!(d.tap_rejected && d.won.is_none());
}

#[test]
fn capture_pan_is_the_eager_sole_winner() {
    let mut arenas = GestureArenas::default();
    let a = arena(&mut arenas, &[(R::CapturePan, HIT, 0)], (false, false));
    let d = a.close();
    assert_eq!(d.won.map(|m| m.kind), Some(R::CapturePan));
    assert!(!a.taken_over());
    assert!(a.on_move([300.0, 300.0], ts(16), |_, _| true).won.is_none());
}

#[test]
fn tap_wins_a_release_within_slop() {
    let mut arenas = GestureArenas::default();
    let a = arena(&mut arenas, &[(R::Tap, HIT, 0), (R::ScrollDrag, HIT, 2)], (true, true));
    assert!(a.close().won.is_none());
    assert!(a.on_move([104.0, 103.0], ts(16), |_, _| unreachable!("within slop")).won.is_none());
    let d = a.on_up([104.0, 103.0], ts(32));
    assert_eq!(d.won.map(|m| m.kind), Some(R::Tap));
    assert!(!d.tap_rejected);
}

#[test]
fn scroll_wins_past_slop_when_the_chain_can_consume() {
    let mut arenas = GestureArenas::default();
    let a = arena(&mut arenas, &[(R::Tap, HIT, 0), (R::ScrollDrag, HIT, 2)], (true, true));
    let _ = a.close();
    let mut asked = None;
    let d = a.on_move([103.0, 80.0], ts(16), |dx, dy| {
        asked = Some((dx, dy));
        true
    });
    // Dominant vertical axis, opposite to the finger (content scrolls down as the finger lifts).
    assert_eq!(asked, Some((0.0, 20.0)));
    assert_eq!(d.won.map(|m| m.kind), Some(R::ScrollDrag));
    assert!(d.tap_rejected && a.taken_over() && a.scrolling());
    // Asked once: no mid-gesture re-arbitration.
    assert!(a.on_move([103.0, 20.0], ts(32), |_, _| unreachable!("asked once")).won.is_none());
}

#[test]
fn scroll_rejects_when_the_chain_cannot_consume_or_touch_action_forbids_the_axis() {
    for (pan, can) in [((true, true), false), ((true, false), true)] {
        let mut arenas = GestureArenas::default();
        let a = arena(&mut arenas, &[(R::Tap, HIT, 0), (R::ScrollDrag, HIT, 2)], pan);
        let _ = a.close();
        let d = a.on_move([100.0, 60.0], ts(16), |_, _| can);
        assert!(d.won.is_none_or(|m| m.kind == R::Tap), "{pan:?}: {d:?}");
        assert!(d.tap_rejected);
        assert!(!a.taken_over());
        assert!(a.members().iter().all(|m| m.state == MemberState::Rejected || m.kind == R::Tap));
    }
}

#[test]
fn long_press_arms_on_the_frame_clock_and_wins_at_its_deadline() {
    let mut arenas = GestureArenas::default();
    let a = arenas.begin(TOUCH, [100.0, 100.0], ts(200), SLOP, (true, true)).unwrap();
    a.add(R::Tap, HIT, 0);
    a.add(R::ContextMenu, MENU, 1);
    a.start_long_press(500);
    assert!(a.close().won.is_none());
    assert_eq!(arenas.demand(1_000), TickDemand::NextFrame);
    arenas.arm(1_000);
    assert_eq!(arenas.demand(1_100), TickDemand::AfterMs(400));
    assert!(arenas.fire_due(1_499).is_none());
    let (key, d, fired_ts) = arenas.fire_due(1_500).unwrap();
    assert_eq!(key, TOUCH);
    assert_eq!(fired_ts, ts(700), "event-clock timestamp advances by elapsed wait, not frame clock");
    assert_eq!(d.won, Some(super::ArenaMember { kind: R::ContextMenu, node: MENU, state: MemberState::Accepted }));
    assert!(d.tap_rejected);
    assert_eq!(arenas.demand(1_500), TickDemand::Idle);
    assert!(arenas.get(TOUCH).unwrap().taken_over());
}

#[test]
fn slop_and_release_disarm_the_long_press() {
    for slop_first in [true, false] {
        let mut arenas = GestureArenas::default();
        let a = arena(&mut arenas, &[(R::Tap, HIT, 0), (R::ContextMenu, MENU, 1)], (true, true));
        a.start_long_press(500);
        let _ = a.close();
        let d = if slop_first { a.on_move([100.0, 130.0], ts(16), |_, _| true) } else { a.on_up([100.0, 100.0], ts(16)) };
        // Past the slop the menu rejects (a default tap win is no takeover); a quick release taps.
        assert!(!d.won.is_some_and(|m| m.kind == R::ContextMenu));
        assert_eq!(arenas.demand(0), TickDemand::Idle);
        arenas.arm(0);
        assert!(arenas.fire_due(10_000).is_none());
    }
}

#[test]
fn a_sole_takeover_member_never_wins_by_default() {
    let mut arenas = GestureArenas::default();
    let a = arena(&mut arenas, &[(R::Tap, HIT, 0), (R::ContextMenu, MENU, 1), (R::ScrollDrag, HIT, 2)], (true, true));
    a.start_long_press(500);
    let _ = a.close();
    // The scroll cannot consume: it rejects, then the menu and the tap; nothing takes over.
    let d = a.on_move([100.0, 60.0], ts(16), |_, _| false);
    assert!(!a.taken_over(), "{d:?}");
}

#[test]
fn cancel_rejects_everyone() {
    let mut arenas = GestureArenas::default();
    let a = arena(&mut arenas, &[(R::Tap, HIT, 0), (R::ContextMenu, MENU, 1)], (true, true));
    a.start_long_press(500);
    let _ = a.close();
    let d = a.on_cancel();
    assert!(d.tap_rejected && d.won.is_none());
    assert!(a.members().iter().all(|m| m.state == MemberState::Rejected));
    assert_eq!(arenas.demand(0), TickDemand::Idle);
    assert!(arenas.end(TOUCH).is_some() && arenas.is_empty());
}

#[test]
fn release_velocity_follows_the_finger() {
    let mut arenas = GestureArenas::default();
    let a = arena(&mut arenas, &[(R::Tap, HIT, 0), (R::ScrollDrag, HIT, 2)], (true, true));
    let _ = a.close();
    for (i, y) in [90.0, 70.0, 50.0, 30.0].into_iter().enumerate() {
        let _ = a.on_move([100.0, y], ts(16 * (i as u64 + 1)), |_, _| true);
    }
    let (vx, vy) = a.velocity_at(64);
    assert_eq!(vx, 0.0);
    assert!(vy < -1_000.0, "{vy}");
    // A pause beyond the DRAG reset zeroes it.
    assert_eq!(a.velocity_at(1_000), (0.0, 0.0));
}

#[test]
fn table_is_fixed_capacity() {
    let mut arenas = GestureArenas::default();
    for id in 0..crate::tracker::MAX_ACTIVE_POINTERS as u32 {
        assert!(arenas.begin(PointerKey::new(PointerType::Touch, id), [0.0; 2], ts(0), SLOP, (true, true)).is_some());
    }
    assert!(arenas.begin(PointerKey::new(PointerType::Touch, 99), [0.0; 2], ts(0), SLOP, (true, true)).is_none());
    // Re-beginning a live key reuses its slot.
    assert!(arenas.begin(PointerKey::new(PointerType::Touch, 3), [0.0; 2], ts(0), SLOP, (true, true)).is_some());
}

#[test]
fn pinch_zoom_rotate_deadzone_unwrap_and_third_finger_handoff() {
    use core::f32::consts::FRAC_PI_2;
    use nativeview_tables::tables::TouchAction;
    use super::{PinchConfig, PinchPhase, PinchTransformRecognizer};

    let t1 = PointerKey::new(PointerType::Touch, 1);
    let t2 = PointerKey::new(PointerType::Touch, 2);
    let t3 = PointerKey::new(PointerType::Touch, 3);

    let mut r = PinchTransformRecognizer::new(PinchConfig::new());

    // Single finger stays Idle.
    let u = r.pointer_down(t1, [100.0, 100.0], TouchAction::AUTO);
    assert_eq!(u.phase, PinchPhase::Idle);

    // Second finger arms gesture at centroid (150, 100), span = 100dp.
    let u = r.pointer_down(t2, [200.0, 100.0], TouchAction::AUTO);
    assert_eq!(u.phase, PinchPhase::Armed);
    assert_eq!(u.sample.pointer_count, 2);
    assert!((u.sample.focal_point[0] - 150.0).abs() < 1e-3);
    assert!((u.sample.span_dp - 100.0).abs() < 1e-3);

    // Sub-slop micro-jitter (1% scale) remains Armed.
    let u = r.pointer_move(t2, [201.0, 100.0]);
    assert_eq!(u.phase, PinchPhase::Armed);

    // Expand to 200dp span -> Active, cumulative scale == 2.0.
    let _ = r.pointer_move(t1, [50.0, 100.0]);
    let u = r.pointer_move(t2, [250.0, 100.0]);
    assert_eq!(u.phase, PinchPhase::Active);
    assert!((u.sample.scale - 2.0).abs() < 1e-3, "got {}", u.sample.scale);
    assert!((u.sample.rotation_rad).abs() < 1e-4);

    // Continuous rotation across +PI/-PI boundary (5 quarter-turns = 450 deg = 2.5*PI).
    let radius = 100.0f32;
    for step in 1..=10 {
        let theta = (step as f32) * (FRAC_PI_2 * 0.5); // 45 deg per step
        let dx = radius * theta.cos();
        let dy = radius * theta.sin();
        let _ = r.pointer_move(t1, [150.0 - dx, 100.0 - dy]);
        let u = r.pointer_move(t2, [150.0 + dx, 100.0 + dy]);
        assert_eq!(u.phase, PinchPhase::Active);
    }
    let expected_rot = 5.0 * FRAC_PI_2;
    let u = r.pointer_move(t2, [150.0, 200.0]); // stay at 450 deg (cos=0, sin=1)
    assert!(
        (u.sample.rotation_rad - expected_rot).abs() < 1e-2,
        "expected unwrapped {expected_rot}, got {}",
        u.sample.rotation_rad
    );

    // Adding a 3rd finger preserves cumulative scale & rotation with zero jump (scale_delta == 1.0).
    let scale_before = u.sample.scale;
    let rot_before = u.sample.rotation_rad;
    let u3 = r.pointer_down(t3, [220.0, 140.0], TouchAction::AUTO);
    assert_eq!(u3.phase, PinchPhase::Active);
    assert_eq!(u3.sample.pointer_count, 3);
    assert!((u3.sample.scale - scale_before).abs() < 1e-4);
    assert!((u3.sample.scale_delta - 1.0).abs() < 1e-4);
    assert!((u3.sample.rotation_rad - rot_before).abs() < 1e-4);
    assert_eq!(u3.sample.translation_delta, [0.0, 0.0]);

    // Lifting 3rd finger stays Active with zero jump; lifting 2nd ends cleanly.
    let u_drop3 = r.pointer_up(t3);
    assert_eq!(u_drop3.phase, PinchPhase::Active);
    assert_eq!(u_drop3.sample.pointer_count, 2);
    let u_end = r.pointer_up(t2);
    assert_eq!(u_end.phase, PinchPhase::Ended);
    assert_eq!(r.phase(), PinchPhase::Idle);

    // TouchAction without PINCH_ZOOM cancels any armed/active pinch.
    let mut r2 = PinchTransformRecognizer::default();
    let _ = r2.pointer_down(t1, [0.0, 0.0], TouchAction::AUTO);
    let _ = r2.pointer_down(t2, [100.0, 0.0], TouchAction::AUTO);
    assert_eq!(r2.phase(), PinchPhase::Armed);
    let c = r2.pointer_down(t3, [50.0, 50.0], TouchAction::PAN_Y);
    assert_eq!(c.phase, PinchPhase::Cancelled);
    assert_eq!(r2.phase(), PinchPhase::Idle);
}
