//! A control that claims the press, such as a slider, keeps the contact from the gestures around it: the row does not move
//! with the thumb, and holding the thumb is no long press on the row.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_tables::tables::{Interaction, PointerCaptureMode};
use nativeview_view::{Node, table_fn};

use super::fixture::{BOTH, Down, Log, Move, Stage, Up, ViewFx, id_slot, log, place, push, take};

/// How a control says that the contact is its own.
#[derive(Clone, Copy, Debug)]
enum Claim {
    Asks,
    Declares,
}

/// A row of 400 by 100 with a control in its left half.
fn row(stage: Stage, claim: Claim) -> (ViewFx, Log, Rc<Cell<u32>>) {
    let (heard, moves) = (log(), Rc::new(Cell::new(0)));
    let (out, count) = (heard.clone(), Rc::clone(&moves));
    let host = ViewFx::new(stage, move || {
        let control = Node::new()
            .with(place(&id_slot(), 0.0, 0.0, 200.0, 100.0))
            .on_pointer(Move, move |_| count.set(count.get() + 1));
        let control = match claim {
            Claim::Asks => control.on_pointer(Down, |cx| assert!(cx.set_pointer_capture(cx.current_target()))),
            Claim::Declares => control.with(table_fn(|tx, node| {
                tx.edit::<Interaction>(node).capture_mode(PointerCaptureMode::OnPrimaryDown);
            })),
        };
        let (swipe, hold) = (out.clone(), out.clone());
        let row = Node::new()
            .with(place(&id_slot(), 0.0, 100.0, 400.0, 100.0))
            .gesture(Gesture::pan_horizontal().on_start(move |_| push(&swipe, "swipe")).on_end(move |_| push(&out, "end")))
            .on_long_press(move |_| push(&hold, "hold"))
            .child(control);
        Node::new().with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0)).child(row)
    });
    (host, heard, moves)
}

fn every(mut check: impl FnMut(Stage, Claim)) {
    for stage in BOTH {
        for claim in [Claim::Asks, Claim::Declares] {
            check(stage, claim);
        }
    }
}

#[test]
fn a_row_does_not_move_with_the_thumb_of_a_slider_in_it() {
    every(|stage, claim| {
        for steps in [150, 30, 2] {
            let (mut host, heard, moves) = row(stage, claim);
            host.touch(Down, 1, 0, 20.0, 150.0);
            let end = host.drag(1, 0, [20.0, 150.0], [170.0, 150.0], steps);
            host.touch(Up, 1, end + 16, 170.0, 150.0);
            assert_eq!(take(&heard), [""; 0], "{stage:?} {claim:?} in {steps} steps");
            assert_eq!(moves.get(), steps, "{stage:?} {claim:?}: the slider hears all of it");
            // Beside the slider, the row is its own again.
            host.touch(Down, 2, end + 500, 390.0, 150.0);
            let end = host.drag(2, end + 500, [390.0, 150.0], [250.0, 150.0], steps);
            host.touch(Up, 2, end + 16, 250.0, 150.0);
            assert_eq!(take(&heard), ["swipe", "end"], "{stage:?} {claim:?} in {steps} steps");
        }
    });
}

#[test]
fn holding_the_thumb_is_no_long_press_on_the_row() {
    every(|stage, claim| {
        let (mut host, heard, moves) = row(stage, claim);
        host.touch(Down, 1, 0, 20.0, 150.0);
        for ms in [16, 200, 400, 600, 800] {
            host.tick(ms);
        }
        let _end = host.drag(1, 800, [20.0, 150.0], [100.0, 150.0], 8);
        assert_eq!((take(&heard), moves.get()), (vec![], 8), "{stage:?} {claim:?}");
    });
}

#[test]
fn a_second_finger_on_the_slider_does_not_stop_the_row() {
    every(|stage, claim| {
        let (mut host, heard, _) = row(stage, claim);
        host.touch(Down, 1, 0, 390.0, 150.0);
        let end = host.drag(1, 0, [390.0, 150.0], [330.0, 150.0], 6);
        assert_eq!(take(&heard), ["swipe"], "{stage:?} {claim:?}");
        host.touch(Down, 2, end + 8, 20.0, 150.0);
        host.touch(Move, 1, end + 16, 300.0, 150.0);
        assert_eq!(take(&heard), [""; 0], "{stage:?} {claim:?}: it goes on");
        host.touch(Up, 2, end + 24, 20.0, 150.0);
        host.touch(Up, 1, end + 32, 300.0, 150.0);
        assert_eq!(take(&heard), ["end"], "{stage:?} {claim:?}");
    });
}

/// A surface that recognizes by itself does not hear where a contact ends that the slider keeps.
#[test]
fn many_presses_on_the_slider_leave_nothing_behind() {
    every(|stage, claim| {
        let (mut host, heard, _) = row(stage, claim);
        let mut ms = 0;
        for id in 1..=30 {
            host.touch(Down, id, ms, 20.0, 150.0);
            ms = host.drag(id, ms, [20.0, 150.0], [60.0, 150.0], 4) + 16;
            host.touch(Up, id, ms, 60.0, 150.0);
            ms += 500;
        }
        assert_eq!(take(&heard), [""; 0], "{stage:?} {claim:?}");
        host.touch(Down, 31, ms, 390.0, 150.0);
        let end = host.drag(31, ms, [390.0, 150.0], [250.0, 150.0], 20);
        host.touch(Up, 31, end + 16, 250.0, 150.0);
        assert_eq!(take(&heard), ["swipe", "end"], "{stage:?} {claim:?}");
    });
}
