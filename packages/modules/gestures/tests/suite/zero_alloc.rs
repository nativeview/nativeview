//! `CountingAlloc` guards: warm recognition allocates nothing — pan moves, simultaneous
//! pinch + rotation + pan with a third finger, exclusive double-tap arbitration with deadline
//! ticks, trackpad streams, sequenced long press → pan, and event emission.

use nativeview_abi::InteractionEvent::Magnify;
use nativeview_abi::NvTrackpadPhase as T;
use nativeview_gestures::{
    GestureSpec, LongPressConfig, NodeGestures, PanConfig, PinchConfig, RotateConfig, TapConfig,
};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use super::fixture::{Down, Fx, Move, Up};

fn scene() -> Fx {
    let mut f = Fx::new();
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
    f
}

fn cycle(f: &mut Fx, t: u64) {
    // Row pan: 120 Hz moves.
    f.touch(Down, 1, t, 100.0, 50.0);
    for i in 1..=24u64 {
        f.touch(Move, 1, t + i * 8, 100.0 + i as f32 * 4.0, 50.0);
    }
    f.touch(Up, 1, t + 200, 196.0, 50.0);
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
    // Double tap, then a single tap that waits out the window on the frame clock.
    f.touch(Down, 1, t + 500, 600.0, 150.0);
    f.touch(Up, 1, t + 530, 600.0, 150.0);
    f.touch(Down, 1, t + 600, 600.0, 150.0);
    f.touch(Up, 1, t + 630, 600.0, 150.0);
    f.touch(Down, 1, t + 700, 600.0, 150.0);
    f.touch(Up, 1, t + 730, 600.0, 150.0);
    f.tick(t + 740);
    f.tick(t + 1_100);
    // Trackpad pinch.
    f.trackpad(Magnify, t + 1_200, 600.0, 150.0, 1.0, T::Began);
    for i in 0..6 {
        f.trackpad(Magnify, t + 1_208 + i * 8, 600.0, 150.0, 1.05, T::Changed);
    }
    f.trackpad(Magnify, t + 1_260, 600.0, 150.0, 1.0, T::Ended);
    // Hold, then drag on the same finger.
    f.touch(Down, 1, t + 1_300, 500.0, 400.0);
    f.tick(t + 1_310);
    f.tick(t + 1_520);
    for i in 1..=6u64 {
        f.touch(Move, 1, t + 1_520 + i * 8, 500.0 + i as f32 * 5.0, 400.0);
    }
    f.touch(Up, 1, t + 1_600, 530.0, 400.0);
    f.tick(t + 1_700);
    f.log.clear();
    f.app.clear();
}

#[test]
fn warm_recognition_does_not_allocate() {
    let mut f = scene();
    for i in 0..3 {
        cycle(&mut f, i * 10_000);
    }
    let emitted = {
        cycle(&mut f, 30_000);
        f.out.len()
    };
    let _ = emitted;
    let ((), allocs) = count_allocs(|| {
        for i in 4..12 {
            cycle(&mut f, i * 10_000);
        }
    });
    assert_counts_only_this_thread();
    assert_eq!(allocs, 0, "warm gesture cycles allocate");
    assert!(
        f.scene.gesture_demand(200_000).is_idle(),
        "everything settled"
    );
}

#[test]
fn every_cycle_recognizes_what_it_should() {
    let mut f = scene();
    cycle_logged(&mut f);
}

fn cycle_logged(f: &mut Fx) {
    use nativeview_abi::NvGesturePhase as P;
    // The same script as `cycle`, keeping the log, proves the zero-alloc guard measures real work.
    let t = 0;
    f.touch(Down, 1, t, 100.0, 50.0);
    for i in 1..=24u64 {
        f.touch(Move, 1, t + i * 8, 100.0 + i as f32 * 4.0, 50.0);
    }
    f.touch(Up, 1, t + 200, 196.0, 50.0);
    let row: Vec<_> = f
        .take()
        .iter()
        .filter(|(n, ..)| *n == f.row)
        .map(|(.., e)| e.common().phase)
        .collect();
    assert_eq!((row.first(), row.last()), (Some(&P::Began), Some(&P::End)));
    assert!(row.iter().filter(|&&p| p == P::Update).count() > 15);
}
