//! A gesture that activates takes its contacts for its node, on every host: whoever follows the same contact from
//! further out, as a navigator does, learns of it and lets go. Otherwise one swipe does two things.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, TimestampUs};
use nativeview_engine::ext::gesture::{PointerPhase, PointerSample};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::GestureEngineState;
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_view::Node;

use super::fixture::{BOTH, Cancel, Down, Log, Move, Stage, Up, ViewFx, id_slot, log, place, push, take};
use super::race::Foreign;

/// Who follows a contact with plain listeners, as the navigators of the router do.
fn follower(log: &Log) -> Node {
    [Down, Move, Up, Cancel].into_iter().fold(Node::new(), |node, kind| {
        let log = log.clone();
        node.on_pointer(kind, move |cx| {
            let owner = cx.explicit_pointer_capture_target();
            let is_free = owner.is_none_or(|owner| owner == cx.current_target());
            push(&log, format!("{kind:?} {}", if is_free { "free" } else { "taken" }));
        })
    })
}

struct Fx {
    host: ViewFx,
    log: Log,
    row: NodeId,
}

impl Fx {
    /// A row with a gesture in something that follows contacts.
    fn new(stage: Stage, gesture: impl FnOnce(Node) -> Node + 'static) -> Self {
        let (log, id) = (log(), id_slot());
        let (outer, slot) = (log.clone(), Rc::clone(&id));
        let host = ViewFx::new(stage, move || {
            let row = gesture(Node::new().with(place(&slot, 0.0, 100.0, 400.0, 100.0)));
            follower(&outer).with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0)).child(row)
        });
        Self { host, log, row: id.get() }
    }

    /// What the follower still takes for its own contact.
    fn free(&self) -> Vec<String> {
        take(&self.log).into_iter().filter(|heard| heard.ends_with("free") && !heard.starts_with("PointerCancel")).collect()
    }
}

fn swipe(node: Node) -> Node {
    node.gesture(Gesture::pan_horizontal().on_start(|_| ()))
}

#[test]
fn a_swipe_takes_the_contact_from_whoever_follows_it_further_out() {
    for stage in BOTH {
        let mut f = Fx::new(stage, swipe);
        f.host.touch(Down, 1, 0, 300.0, 150.0);
        f.host.touch(Move, 1, 16, 297.0, 150.0);
        assert_eq!(f.free(), ["PointerDown free", "PointerMove free"], "{stage:?}: it decides nothing yet");
        // The sample that activates the swipe is past the slop of the follower too.
        let end = f.host.drag(1, 16, [297.0, 150.0], [100.0, 150.0], 6);
        f.host.touch(Up, 1, end + 16, 100.0, 150.0);
        assert_eq!(f.free(), [""; 0], "{stage:?}");
        // The next contact is free again.
        f.host.touch(Down, 2, 1_000, 300.0, 150.0);
        f.host.touch(Up, 2, 1_016, 300.0, 150.0);
        assert_eq!(f.free(), ["PointerDown free", "PointerUp free"], "{stage:?}");
    }
}

#[test]
fn a_contact_that_moves_the_other_way_stays_free() {
    for stage in BOTH {
        let mut f = Fx::new(stage, swipe);
        f.host.touch(Down, 1, 0, 300.0, 150.0);
        let end = f.host.drag(1, 0, [300.0, 150.0], [300.0, 20.0], 4);
        f.host.touch(Up, 1, end + 16, 300.0, 20.0);
        let expected = ["PointerDown free"].into_iter().chain(["PointerMove free"; 4]).chain(["PointerUp free"]);
        assert_eq!(f.free(), expected.collect::<Vec<_>>(), "{stage:?}");
    }
}

#[test]
fn a_hold_takes_the_contact_before_it_moves_on() {
    for stage in BOTH {
        let mut f = Fx::new(stage, |node| node.on_long_press(|_| ()));
        f.host.touch(Down, 1, 0, 300.0, 150.0);
        for ms in [16, 200, 400, 600, 800] {
            f.host.tick(ms);
        }
        let _before = f.free();
        let end = f.host.drag(1, 800, [300.0, 150.0], [100.0, 150.0], 4);
        f.host.touch(Up, 1, end + 16, 100.0, 150.0);
        assert_eq!(f.free(), [""; 0], "{stage:?}");
    }
}

#[test]
fn a_tap_takes_nothing_that_lasts() {
    for stage in BOTH {
        let taps = Rc::new(Cell::new(0));
        let count = Rc::clone(&taps);
        let mut f = Fx::new(stage, move |node| node.on_double_tap(move |_| count.set(count.get() + 1)));
        for (id, ms) in [(1, 0), (2, 100)] {
            f.host.touch(Down, id, ms, 300.0, 150.0);
            f.host.touch(Up, id, ms + 16, 300.0, 150.0);
        }
        assert_eq!(taps.get(), 1, "{stage:?}");
        let _taps = f.free();
        f.host.touch(Down, 3, 2_000, 300.0, 150.0);
        let end = f.host.drag(3, 2_000, [300.0, 150.0], [100.0, 150.0], 2);
        f.host.touch(Up, 3, end + 16, 100.0, 150.0);
        assert_eq!(f.free(), ["PointerDown free", "PointerMove free", "PointerMove free", "PointerUp free"], "{stage:?}");
    }
}

#[test]
fn a_control_keeps_a_contact_that_it_claimed() {
    let moves = Rc::new(Cell::new(0));
    let count = Rc::clone(&moves);
    let mut f = Fx::new(Stage::Three, move |node| {
        let control = Node::new()
            .with(place(&id_slot(), 0.0, 0.0, 400.0, 100.0))
            .on_pointer(Down, |cx| assert!(cx.set_pointer_capture(cx.current_target())))
            .on_pointer(Move, move |cx| {
                assert_eq!(cx.explicit_pointer_capture_target(), Some(cx.current_target()));
                count.set(count.get() + 1);
            });
        swipe(node).child(control)
    });
    f.host.touch(Down, 1, 0, 300.0, 150.0);
    let _end = f.host.drag(1, 0, [300.0, 150.0], [100.0, 150.0], 4);
    assert_eq!(moves.get(), 4, "the swipe around it takes nothing");
}

/// In a browser the engine is outside the scene. It tells of the activation, and the browser goes on with the samples.
#[test]
fn an_engine_that_cancels_no_contact_takes_it_all_the_same() {
    let mut f = Fx::new(Stage::Three, swipe);
    let mut engine = GestureEngineState::new();
    let (mut side, mut batch) = (EventBatchBuf::new(), EventBatchBuf::new());
    let samples = [
        (Down, PointerPhase::Down, 300.0),
        (Move, PointerPhase::Move, 200.0),
        (Move, PointerPhase::Move, 100.0),
        (Up, PointerPhase::Up, 100.0),
    ];
    for (ms, (kind, phase, x)) in (0..).step_by(16).zip(samples) {
        side.clear();
        let sample = PointerSample {
            key: PointerKey::new(PointerType::Touch, 1),
            phase,
            button: 0,
            buttons: u16::from(phase != PointerPhase::Up),
            x,
            y: 150.0,
            primary: true,
            modifiers: EventFlags::EMPTY,
            timestamp: TimestampUs(ms * 1_000),
            ext: None,
        };
        engine.on_pointer(&mut Foreign { store: f.host.surface.store(), hit: Some(f.row) }, &sample, &mut side);
        f.host.resolve_touch(kind, 1, ms, x, 150.0);
        batch.clear();
        // It listens before the scene does.
        batch.extend_from_validated(side.as_validated());
        batch.extend_from_validated(f.host.out.as_validated());
        let _ = f.host.surface.dispatch_events(batch.as_validated());
        f.host.apply_captures();
        f.host.reconcile();
    }
    assert_eq!(f.free(), ["PointerDown free"]);
}
