//! `Gesture::manual()`: touch callbacks receive the tracked contacts and a
//! `GestureStateManager` whose commands reach whichever engine recognizes (the scene's published
//! queue in Stage 2, the surface's own engine in Stage 3).

use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_view::Node;

use super::fixture::{BOTH, Cancel, Down, Log, Move, Stage, Up, ViewFx, id_slot, log, place, push, take};

/// Activates once the first contact travelled 50 dp right, fails on a third contact, ends when
/// the last contact lifts.
fn scene(stage: Stage) -> (ViewFx, Log) {
    let log = log();
    let l = log.clone();
    let f = ViewFx::new(stage, move || {
        let (a, b, c, d, e, g, h, i) = (
            l.clone(),
            l.clone(),
            l.clone(),
            l.clone(),
            l.clone(),
            l.clone(),
            l.clone(),
            l,
        );
        Node::new().child(
            Node::new().with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0)).gesture(
                Gesture::manual()
                    .on_touches_down(move |t, m| {
                        push(&a, format!("down {}", t.touches().len()));
                        if t.touches().len() == 3 {
                            assert!(m.fail());
                        }
                    })
                    .on_touches_move(move |t, m| {
                        let first = t.touches()[0];
                        push(&b, format!("move {:.0}", first.x));
                        if first.x >= 150.0 {
                            assert!(m.activate());
                        }
                    })
                    .on_touches_up(move |t, m| {
                        push(&c, format!("up {}", t.touches().len()));
                        if t.touches().len() == 1 {
                            assert!(m.end());
                        }
                    })
                    .on_touches_cancel(move |_, _| push(&d, "touch cancel"))
                    .on_begin(move |_| push(&e, "begin"))
                    .on_start(move |_| push(&g, "start"))
                    .on_end(move |_| push(&h, "end"))
                    .on_finalize(move |ok| push(&i, format!("finalize {ok}"))),
            ),
        )
    });
    (f, log)
}

#[test]
fn touches_drive_activation_and_end_through_the_manager() {
    for stage in BOTH {
        let (mut f, log) = scene(stage);
        f.touch(Down, 1, 0, 100.0, 100.0);
        f.touch(Move, 1, 16, 120.0, 100.0);
        f.touch(Move, 1, 32, 160.0, 100.0);
        f.touch(Move, 1, 48, 170.0, 100.0);
        f.touch(Up, 1, 64, 170.0, 100.0);
        let got = take(&log);
        // `activate` on the 160 move: the 170 move still reports (activating twice is harmless).
        assert_eq!(
            got,
            [
                "down 1", "begin", "move 120", "move 160", "start", "move 170", "up 1", "end",
                "finalize true"
            ],
            "{stage:?}"
        );
    }
}

#[test]
fn a_third_contact_fails_it_and_contacts_report_every_change() {
    for stage in BOTH {
        let (mut f, log) = scene(stage);
        f.touch(Down, 1, 0, 100.0, 100.0);
        f.touch(Down, 2, 8, 200.0, 100.0);
        f.touch(Move, 2, 16, 210.0, 110.0);
        f.touch(Down, 3, 24, 300.0, 100.0);
        let got = take(&log);
        assert_eq!(
            got,
            ["down 1", "begin", "down 2", "move 100", "down 3", "finalize false"],
            "{stage:?}"
        );
        // Once failed, the contacts report nothing until they all lifted.
        f.touch(Up, 3, 40, 300.0, 100.0);
        f.touch(Up, 2, 41, 210.0, 110.0);
        f.touch(Up, 1, 42, 100.0, 100.0);
        assert!(take(&log).is_empty(), "{stage:?}");
    }
}

#[test]
fn an_os_cancel_reports_the_cancelled_contact() {
    for stage in BOTH {
        let (mut f, log) = scene(stage);
        f.touch(Down, 1, 0, 100.0, 100.0);
        f.touch(Move, 1, 16, 160.0, 100.0);
        take(&log);
        f.touch(Cancel, 1, 32, 160.0, 100.0);
        assert_eq!(take(&log), ["touch cancel", "finalize false"], "{stage:?}");
    }
}
