//! `Sequenced(LongPress, Pan)` drag-to-reorder, and `on_finalize` pairing every `on_begin`:
//! after `End`, `Failed`, `Cancelled`, and when the node unmounts mid-gesture.

use nativeview_reactive::Signal;
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_view::{Node, Show};

use super::fixture::{BOTH, Cancel, Down, Log, Stage, Up, ViewFx, id_slot, log, place, push, take};

fn reorder(stage: Stage) -> (ViewFx, Log, Signal<bool>) {
    let log = log();
    let shown = std::rc::Rc::new(std::cell::Cell::new(None));
    let (l, s) = (log.clone(), shown.clone());
    let f = ViewFx::new(stage, move || {
        let visible = Signal::new(true);
        s.set(Some(visible));
        Node::new().child(Show::new(visible, move || {
            let (a, b, c, d, e, g, h) =
                (l.clone(), l.clone(), l.clone(), l.clone(), l.clone(), l.clone(), l.clone());
            Node::new()
                .with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0))
                .gesture(Gesture::sequenced(
                    Gesture::long_press()
                        .min_duration_ms(300)
                        .on_begin(move |_| push(&a, "press begin"))
                        .on_start(move |_| push(&b, "press start"))
                        .on_finalize(move |ok| push(&c, format!("press finalize {ok}"))),
                    Gesture::pan()
                        .on_start(move |_| push(&d, "drag start"))
                        .on_end(move |ev| push(&e, format!("drag end {:.0}", ev.translation_y)))
                        .on_cancel(move |_| push(&g, "drag cancel"))
                        .on_finalize(move |ok| push(&h, format!("drag finalize {ok}"))),
                ))
        }))
    });
    let visible = shown.get().expect("mounted");
    (f, log, visible)
}

/// Press, hold past the long press, and drag 60 dp down; returns the time.
fn lift_and_drag(f: &mut ViewFx) -> u64 {
    f.touch(Down, 1, 0, 100.0, 100.0);
    f.hold(1, 400, [100.0, 100.0]);
    f.drag(1, 400, [100.0, 100.0], [100.0, 160.0], 3)
}

#[test]
fn hold_then_drag_ends_both_and_finalizes_successfully() {
    for stage in BOTH {
        let (mut f, log, _) = reorder(stage);
        let t = lift_and_drag(&mut f);
        f.touch(Up, 1, t + 16, 100.0, 160.0);
        let got = take(&log);
        let pos = |s: &str| got.iter().position(|x| x == s).unwrap_or_else(|| panic!("{stage:?}: {s} in {got:?}"));
        assert!(pos("press begin") < pos("press start") && pos("press start") < pos("drag start"));
        assert!(pos("drag start") < pos("drag end 60") && pos("drag end 60") < pos("drag finalize true"));
        assert_eq!(got.iter().filter(|s| s.starts_with("press finalize")).count(), 1, "{stage:?}: {got:?}");
        assert!(!got.iter().any(|s| s.ends_with("false")), "{stage:?}: {got:?}");
    }
}

#[test]
fn moving_before_the_long_press_fails_and_finalizes_unsuccessfully() {
    for stage in BOTH {
        let (mut f, log, _) = reorder(stage);
        f.touch(Down, 1, 0, 100.0, 100.0);
        let t = f.drag(1, 0, [100.0, 100.0], [100.0, 160.0], 3);
        f.touch(Up, 1, t + 16, 100.0, 160.0);
        assert_eq!(take(&log), ["press begin", "press finalize false"], "{stage:?}");
    }
}

#[test]
fn a_cancelled_drag_cancels_and_finalizes_unsuccessfully() {
    for stage in BOTH {
        let (mut f, log, _) = reorder(stage);
        let t = lift_and_drag(&mut f);
        take(&log);
        f.touch(Cancel, 1, t + 16, 100.0, 160.0);
        let got = take(&log);
        assert!(got.contains(&"drag cancel".into()), "{stage:?}: {got:?}");
        assert_eq!(got.last().map(String::as_str), Some("drag finalize false"), "{stage:?}: {got:?}");
    }
}

#[test]
fn unmounting_mid_gesture_finalizes_once() {
    for stage in BOTH {
        let (mut f, log, visible) = reorder(stage);
        let t = lift_and_drag(&mut f);
        take(&log);
        f.surface.in_root_scope(|| visible.set(false));
        f.reconcile();
        let got = take(&log);
        assert!(got.contains(&"drag finalize false".into()), "{stage:?}: {got:?}");
        assert_eq!(got.iter().filter(|s| s.contains("finalize")).count(), got.len(), "{stage:?}: {got:?}");
        // The contacts keep arriving; nothing fires for the removed node.
        f.touch(Up, 1, t + 16, 100.0, 160.0);
        f.idle(t + 600, [100.0, 160.0]);
        assert!(take(&log).is_empty(), "{stage:?}");
    }
}
