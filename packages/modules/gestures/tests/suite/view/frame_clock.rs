//! Stage 3 deadlines run on the frame clock: a surface whose gestures wait (the double-tap
//! window, a long press) asks for frames (`ReactiveSurface::tick_demand`) and fires them in
//! `ReactiveSurface::tick` with no further sample; an idle surface asks for none.

use nativeview_engine::ext::frame::TickDemand;
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_view::Node;

use super::fixture::{Down, Log, Move, Stage, Up, ViewFx, id_slot, log, place, push, take};

fn scene(root: impl FnOnce(Log) -> Node + 'static) -> (ViewFx, Log) {
    let log = log();
    let l = log.clone();
    (ViewFx::new(Stage::Three, move || Node::new().child(root(l))), log)
}

/// One sample delivered without a frame.
fn sample(f: &mut ViewFx, kind: nativeview_abi::InteractionEvent, ms: u64) {
    f.resolve_touch(kind, 1, ms, 50.0, 50.0);
    f.dispatch();
    f.reconcile();
}

#[test]
fn a_single_tap_fires_on_the_frame_after_the_double_tap_window() {
    let (mut f, log) = scene(|l| {
        let (a, b) = (l.clone(), l);
        Node::new().with(place(&id_slot(), 0.0, 0.0, 100.0, 100.0)).gesture(Gesture::exclusive(
            Gesture::double_tap().on_end(move |_| push(&a, "double")),
            Gesture::tap().on_end(move |_| push(&b, "tap")),
        ))
    });
    assert_eq!(f.surface.tick_demand(0), TickDemand::Idle);
    sample(&mut f, Down, 0);
    sample(&mut f, Up, 40);
    // The deadline arms on the first frame after the sample that set it.
    assert_eq!(f.surface.tick_demand(40), TickDemand::NextFrame);
    f.tick(48);
    let TickDemand::AfterMs(wait) = f.surface.tick_demand(48) else {
        panic!("the double-tap window is armed: {:?}", f.surface.tick_demand(48));
    };
    f.tick(48 + u64::from(wait) - 1);
    assert!(take(&log).is_empty(), "the window is still open");
    f.tick(48 + u64::from(wait));
    assert_eq!(take(&log), ["tap"]);
    assert_eq!(f.surface.tick_demand(48 + u64::from(wait)), TickDemand::Idle);
}

#[test]
fn a_resting_press_becomes_a_long_press_on_a_frame() {
    let (mut f, log) = scene(|l| {
        Node::new()
            .with(place(&id_slot(), 0.0, 0.0, 100.0, 100.0))
            .gesture(Gesture::long_press().on_start(move |_| push(&l, "long press")))
    });
    sample(&mut f, Down, 0);
    f.tick(8);
    let TickDemand::AfterMs(wait) = f.surface.tick_demand(8) else {
        panic!("the long press is armed: {:?}", f.surface.tick_demand(8));
    };
    f.tick(8 + u64::from(wait));
    assert_eq!(take(&log), ["long press"]);
    sample(&mut f, Up, 900);
    f.tick(900);
    assert_eq!(f.surface.tick_demand(900), TickDemand::Idle);
}

#[test]
fn a_surface_without_gestures_never_asks_for_frames() {
    let mut f = ViewFx::new(Stage::Three, || Node::new().with(place(&id_slot(), 0.0, 0.0, 100.0, 100.0)));
    sample(&mut f, Down, 0);
    sample(&mut f, Up, 40);
    assert_eq!(f.surface.tick_demand(40), TickDemand::Idle);
    assert!(!f.surface.tick(400));
}

#[test]
fn a_sample_whose_callbacks_ran_reports_the_batch_handled() {
    // The pan node has no listener of its own: only the Stage 3 interceptor sees the samples,
    // and the host must still render what its callbacks changed.
    let (mut f, log) = scene(|l| {
        Node::new()
            .with(place(&id_slot(), 0.0, 0.0, 200.0, 200.0))
            .gesture(Gesture::pan().on_start(move |_| push(&l, "pan")))
    });
    let step = |f: &mut ViewFx, kind, ms, x| {
        f.resolve_touch(kind, 1, ms, x, 50.0);
        let handled = f.dispatch();
        f.reconcile();
        handled
    };
    assert!(step(&mut f, Down, 0, 50.0), "the pan's Began ran its callbacks");
    assert!(step(&mut f, Move, 16, 90.0), "the pan activated");
    assert_eq!(take(&log), ["pan"]);
    assert!(step(&mut f, Up, 32, 90.0), "the pan ended");
    assert!(!step(&mut f, Move, 48, 95.0), "a stray sample runs no callback: nothing to render");
}
