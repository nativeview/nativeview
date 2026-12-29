//! `CountingAlloc` guards: warm recognition allocates nothing — pan moves, simultaneous
//! pinch + rotation + pan with a third finger, exclusive double-tap arbitration with deadline
//! ticks, trackpad streams, sequenced long press → pan, an edge swipe, a two-finger tap next to a
//! manual recognizer driven through the command queue, and event emission. The same script runs
//! once with every segment's events checked, so the guard measures real recognition.

use nativeview_abi::InteractionEvent::Magnify;
use nativeview_abi::NvGesturePhase as P;
use nativeview_abi::NvTrackpadPhase as T;
use nativeview_gestures::{
    EdgeSwipeRecognizer, GestureEvent, GestureSpec, GestureStateManager, LongPressConfig,
    ManualConfig, NodeGestures, PanConfig, PinchConfig, RotateConfig, ScreenEdge, TapConfig,
    TwoFingerTapRecognizer,
};
use nativeview_store::{ChangeSet, Length, NodeId};
use nativeview_tables::tables::{Layout, Position};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use super::fixture::{Down, Fx, Move, Up};

/// The fixture plus `strip` (300..400 × 0..600): a two-finger tap next to a manual recognizer.
fn scene() -> (Fx, NodeId) {
    let mut f = Fx::new();
    let mut changes = ChangeSet::default();
    let mut tx = f.store.tx();
    let strip = tx.create();
    tx.edit::<Layout>(strip)
        .position(Position::Absolute)
        .inset_left(Length::points(300.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(100.0))
        .height(Length::points(600.0));
    tx.set_children(NodeId::ROOT, &[f.list, f.canvas, f.outer, strip]);
    tx.commit_into(&mut changes);
    f.scene.commit_frame(&f.store, &changes);
    f.set(
        f.canvas,
        NodeGestures::new()
            .gesture(GestureSpec::exclusive([
                GestureSpec::tap(TapConfig::new().count(2)),
                GestureSpec::tap(TapConfig::new()),
            ]))
            .simultaneous_gesture(GestureSpec::simultaneous([
                GestureSpec::pinch(PinchConfig::new()),
                GestureSpec::rotate(RotateConfig::new()),
                GestureSpec::pan(PanConfig::free()),
            ])),
    );
    f.one(
        f.inner,
        GestureSpec::sequenced([
            GestureSpec::long_press(LongPressConfig::new().min_duration_ms(200)),
            GestureSpec::pan(PanConfig::free()),
        ]),
    );
    f.one(f.row, PanConfig::horizontal());
    f.one(
        f.list,
        EdgeSwipeRecognizer::config(ScreenEdge::LEFT, 0.0, 0.0),
    );
    f.one(
        strip,
        GestureSpec::simultaneous([
            GestureSpec::custom(TwoFingerTapRecognizer::config(0, 0.0)),
            GestureSpec::manual(ManualConfig::default()),
        ]),
    );
    (f, strip)
}

/// `(slot, phase)` of `node`'s recorded events.
fn phases(f: &Fx, node: NodeId) -> Vec<(u16, P)> {
    f.log
        .iter()
        .filter(|(n, ..)| *n == node)
        .map(|(_, s, e)| (*s, e.common().phase))
        .collect()
}

fn count(p: &[(u16, P)], slot: u16, phase: P) -> usize {
    p.iter().filter(|&&x| x == (slot, phase)).count()
}

/// Ends a segment: checks its events when `verify`, then drops them (keeping the capacity).
fn segment(f: &mut Fx, verify: bool, check: impl Fn(&Fx)) {
    if verify {
        check(f);
    }
    f.log.clear();
    f.app.clear();
}

fn cycle(f: &mut Fx, strip: NodeId, t: u64, verify: bool) {
    // Row pan: 120 Hz moves.
    f.touch(Down, 1, t, 100.0, 50.0);
    for i in 1..=24u64 {
        f.touch(Move, 1, t + i * 8, 100.0 + i as f32 * 4.0, 50.0);
    }
    f.touch(Up, 1, t + 200, 196.0, 50.0);
    segment(f, verify, |f| {
        let p = phases(f, f.row);
        assert_eq!(
            (p.first(), p.last()),
            (Some(&(0, P::Began)), Some(&(0, P::End)))
        );
        assert!(count(&p, 0, P::Update) > 15, "{p:?}");
    });
    // Two-finger pinch + rotation + pan on the canvas, a third finger joining and leaving.
    f.touch(Down, 1, t + 300, 500.0, 150.0);
    f.touch(Down, 2, t + 301, 700.0, 150.0);
    for i in 1..=8u64 {
        let d = i as f32 * 6.0;
        f.touch(Move, 1, t + 300 + i * 8, 500.0 - d, 150.0 - d * 0.3);
        f.touch(Move, 2, t + 301 + i * 8, 700.0 + d, 150.0 + d * 0.3);
    }
    f.touch(Down, 3, t + 380, 600.0, 250.0);
    f.touch(Move, 3, t + 388, 610.0, 252.0);
    f.touch(Up, 3, t + 396, 610.0, 252.0);
    f.touch(Up, 2, t + 404, 750.0, 165.0);
    f.touch(Move, 1, t + 412, 430.0, 120.0);
    f.touch(Up, 1, t + 420, 430.0, 120.0);
    segment(f, verify, |f| {
        let p = phases(f, f.canvas);
        // Both taps fail on the movement; pinch, rotation and pan (once the centroid moves
        // after the spread) each run to the end.
        assert_eq!(
            (count(&p, 0, P::Failed), count(&p, 1, P::Failed)),
            (1, 1),
            "{p:?}"
        );
        for slot in [2, 3, 4] {
            assert_eq!(
                (count(&p, slot, P::Active), count(&p, slot, P::End)),
                (1, 1),
                "{p:?}"
            );
        }
        assert!(
            count(&p, 2, P::Update) >= 10 && count(&p, 3, P::Update) >= 4,
            "{p:?}"
        );
    });
    // Double tap, then a single tap that waits out the window on the frame clock.
    f.touch(Down, 1, t + 500, 600.0, 150.0);
    f.touch(Up, 1, t + 530, 600.0, 150.0);
    f.touch(Down, 1, t + 600, 600.0, 150.0);
    f.touch(Up, 1, t + 630, 600.0, 150.0);
    f.touch(Down, 1, t + 700, 600.0, 150.0);
    f.touch(Up, 1, t + 730, 600.0, 150.0);
    f.tick(t + 740);
    f.tick(t + 1_100);
    segment(f, verify, |f| {
        let taps: Vec<_> = f
            .log
            .iter()
            .filter_map(|(n, s, e)| match e {
                GestureEvent::Tap(t) if *n == f.canvas && t.common.phase == P::End => {
                    Some((*s, t.tap_count))
                }
                _ => None,
            })
            .collect();
        assert_eq!(taps, [(0, 2), (1, 1)], "a double tap, then a single tap");
    });
    // Trackpad pinch.
    f.trackpad(Magnify, t + 1_200, 600.0, 150.0, 1.0, T::Began);
    for i in 0..6 {
        f.trackpad(Magnify, t + 1_208 + i * 8, 600.0, 150.0, 1.05, T::Changed);
    }
    f.trackpad(Magnify, t + 1_260, 600.0, 150.0, 1.0, T::Ended);
    segment(f, verify, |f| {
        let p = phases(f, f.canvas);
        assert_eq!(p.first(), Some(&(2, P::Began)), "{p:?}");
        assert_eq!(p.last(), Some(&(2, P::End)), "{p:?}");
        assert_eq!(count(&p, 2, P::Active), 1, "{p:?}");
    });
    // Hold, then drag on the same finger.
    f.touch(Down, 1, t + 1_300, 500.0, 400.0);
    f.tick(t + 1_310);
    f.tick(t + 1_520);
    for i in 1..=6u64 {
        f.touch(Move, 1, t + 1_520 + i * 8, 500.0 + i as f32 * 5.0, 400.0);
    }
    f.touch(Up, 1, t + 1_600, 530.0, 400.0);
    f.tick(t + 1_700);
    segment(f, verify, |f| {
        let p = phases(f, f.inner);
        for slot in [0, 1] {
            assert_eq!(
                (count(&p, slot, P::Active), count(&p, slot, P::End)),
                (1, 1),
                "{p:?}"
            );
        }
    });
    // Edge swipe from the left edge of the list.
    f.touch(Down, 1, t + 2_000, 6.0, 300.0);
    for i in 1..=6u64 {
        f.touch(Move, 1, t + 2_000 + i * 8, 6.0 + i as f32 * 12.0, 301.0);
    }
    f.touch(Up, 1, t + 2_060, 78.0, 301.0);
    segment(f, verify, |f| {
        let p = phases(f, f.list);
        assert_eq!(p.first(), Some(&(0, P::Began)), "{p:?}");
        assert_eq!(
            (count(&p, 0, P::Active), p.last()),
            (1, Some(&(0, P::End))),
            "{p:?}"
        );
    });
    // Two-finger tap next to a manual recognizer the app activates through the queue.
    f.touch(Down, 1, t + 2_200, 330.0, 200.0);
    f.touch(Down, 2, t + 2_210, 370.0, 200.0);
    let _ = GestureStateManager::new(f.commands.clone(), strip, 1).activate();
    f.tick(t + 2_220);
    f.touch(Up, 1, t + 2_260, 330.0, 200.0);
    f.touch(Up, 2, t + 2_270, 370.0, 200.0);
    f.tick(t + 2_700);
    segment(f, verify, |f| {
        let p = phases(f, strip);
        assert_eq!(
            (count(&p, 0, P::Active), count(&p, 0, P::End)),
            (1, 1),
            "the two-finger tap completes: {p:?}"
        );
        assert_eq!(
            (count(&p, 1, P::Active), count(&p, 1, P::End)),
            (1, 1),
            "the commanded manual recognizer: {p:?}"
        );
    });
}

#[test]
fn warm_recognition_does_not_allocate() {
    let (mut f, strip) = scene();
    for i in 0..4 {
        cycle(&mut f, strip, i * 10_000, false);
    }
    let ((), allocs) = count_allocs(|| {
        for i in 4..12 {
            cycle(&mut f, strip, i * 10_000, false);
        }
    });
    assert_counts_only_this_thread();
    assert_eq!(allocs, 0, "warm gesture cycles allocate");
    assert!(
        f.scene.gesture_demand(200_000).is_idle(),
        "everything settled"
    );
    assert!(!f.commands.is_pending());
}

#[test]
fn every_cycle_recognizes_what_it_should() {
    let (mut f, strip) = scene();
    // Cold, then warm: the measured cycles do the same work.
    cycle(&mut f, strip, 0, true);
    cycle(&mut f, strip, 10_000, true);
}

#[test]
fn angular_drag_rubber_band_overscroll_and_settle_allocate_nothing() {
    use nativeview_gestures::{AngularBounds, AngularDrag, AngularDragConfig, AngularDragPhase};

    let cfg = AngularDragConfig::new()
        .bounds(AngularBounds::bounded_apple(-1.0, 1.0))
        .inertia(true);
    let mut drag = AngularDrag::new(cfg);

    let (settled_angle, allocs) = count_allocs(|| {
        // Drag past upper bound (+1.0 rad) into rubber-band overscroll, then release to spring back.
        let mut s = drag.pointer_down(180.0, 100.0, 200.0, 200.0, 0);
        for i in 1..=20u64 {
            let theta = i as f32 * 0.12;
            let x = 100.0 + 80.0 * theta.cos();
            let y = 100.0 + 80.0 * theta.sin();
            s = drag.pointer_move(x, y, 200.0, 200.0, i * 16);
        }
        assert!(s.overscroll_rad > 0.0, "expected rubber-band overscroll: {s:?}");
        // Mid-flight release + pickup tests both angular_rubber_forward and angular_rubber_inverse.
        s = drag.pointer_up(340);
        assert_eq!(s.phase, AngularDragPhase::Settling);
        s = drag.step(0.016);
        assert!(s.animating);
        s = drag.pointer_down(100.0, 180.0, 200.0, 200.0, 360);
        assert_eq!(s.phase, AngularDragPhase::Dragging);
        s = drag.pointer_up(376);
        assert_eq!(s.phase, AngularDragPhase::Settling);
        for _ in 0..180 {
            s = drag.step(0.016);
            if !s.animating {
                break;
            }
        }
        std::hint::black_box(s.angle_rad)
    });
    assert_counts_only_this_thread();
    assert_eq!(allocs, 0, "AngularDrag rubber-band drag/pickup/settle must allocate 0 times");
    assert!((settled_angle - 1.0).abs() < 0.02, "expected settle near +1.0, got {settled_angle}");
}
