//! Long press against the core long-press context menu, pen contacts and pointer counts.

use nativeview_abi::{EventSet, InteractionEvent};
use nativeview_engine::tracker::PointerType;
use nativeview_gestures::{GestureEvent, LongPressConfig, NodeGestures, PointerKinds};
use nativeview_store::ChangeSet;
use nativeview_tables::tables::{Interaction, TouchAction};

use super::fixture::{Cancel, Down, Fx, Move, P, Up};

fn with_menu(f: &mut Fx) {
    let mut tx = f.store.tx();
    let listeners = [
        Down,
        Move,
        Up,
        InteractionEvent::PointerCancel,
        InteractionEvent::Press,
        InteractionEvent::ContextMenu,
    ]
    .into_iter()
    .fold(EventSet::default(), EventSet::with);
    tx.edit::<Interaction>(f.row).listeners(listeners);
    tx.commit_into(&mut ChangeSet::default());
}

#[test]
fn an_engine_long_press_beats_the_core_context_menu() {
    let mut f = Fx::new();
    with_menu(&mut f);
    f.one(f.row, LongPressConfig::new().min_duration_ms(300));
    f.touch(Down, 1, 0, 100.0, 50.0);
    f.tick(1_000);
    f.tick(1_300);
    assert_eq!(f.app_kinds(f.row), [Down, Cancel]);
    let log = f.take();
    let GestureEvent::LongPress(lp) = log
        .iter()
        .find(|(.., e)| e.common().phase == P::Active)
        .unwrap()
        .2
    else {
        panic!()
    };
    assert_eq!((lp.duration_ms.raw(), lp.pointer_type), (300, PointerType::Touch));
    f.tick(1_600);
    f.tick(2_000);
    assert!(
        !f.app_kinds(f.row).contains(&InteractionEvent::ContextMenu),
        "the menu was cancelled: {:?}",
        f.app
    );
    f.touch(Up, 1, 1_100, 100.0, 50.0);
    assert!(
        !f.app_kinds(f.row).contains(&InteractionEvent::Press),
        "no click after a long press"
    );
    let GestureEvent::LongPress(end) = f.take().last().unwrap().2 else {
        panic!()
    };
    assert_eq!((end.common.phase, end.duration_ms.raw()), (P::End, 1_100));
}

fn app_driven_grip() -> Fx {
    let mut f = Fx::new();
    with_menu(&mut f);
    // Like a draggable grip, the row handles pointer movement and manages its own touch-action.
    let hold = LongPressConfig::new()
        .pointer_kinds(PointerKinds::TOUCH)
        .min_duration_ms(300)
        .max_distance_dp(10.0);
    f.set(f.row, NodeGestures::new().manual_touch_action().gesture(hold));
    f.touch_action(f.row, TouchAction::MANIPULATION);
    f
}

#[test]
fn a_touch_hold_on_an_app_driven_grip_preserves_moves_and_release() {
    let mut f = app_driven_grip();
    f.touch(Down, 1, 0, 100.0, 80.0);
    f.tick(1_000);
    f.tick(1_300);
    assert_eq!(f.log.last().map(|(.., e)| e.common().phase), Some(P::Active));
    // Let the menu deadline pass before moving. Keep panning enabled to exercise the
    // recognizer's cancellation of pending scroll independently of any later app claim.
    f.tick(1_600);
    f.touch(Move, 1, 620, 100.0, 20.0);
    f.touch(Move, 1, 640, 100.0, -40.0);
    f.touch(Up, 1, 660, 100.0, -40.0);
    assert_eq!(f.app_kinds(f.row), [Down, Move, Move, Up]);
    assert_eq!(f.scroll_y(), 0.0);
    assert_eq!(f.phases(f.row), [(0, P::Began), (0, P::Active), (0, P::End)]);
}

#[test]
fn lifting_a_stationary_grip_after_activation_releases_without_a_click() {
    let mut f = app_driven_grip();
    f.touch(Down, 1, 0, 100.0, 80.0);
    f.tick(1_000);
    f.tick(1_500);
    f.touch(Up, 1, 520, 100.0, 80.0);
    assert_eq!(f.app_kinds(f.row), [Down, Up]);
    assert_eq!(f.phases(f.row), [(0, P::Began), (0, P::Active), (0, P::End)]);
}

#[test]
fn moving_before_grip_activation_still_scrolls() {
    let mut f = app_driven_grip();
    f.touch(Down, 1, 0, 100.0, 80.0);
    f.touch(Move, 1, 16, 100.0, 20.0);
    f.touch(Up, 1, 32, 100.0, 20.0);
    assert_eq!(f.app_kinds(f.row), [Down, Cancel]);
    assert_eq!(f.scroll_y(), 52.0);
    assert_eq!(f.phases(f.row), [(0, P::Began), (0, P::Failed)]);
}

#[test]
fn setting_touch_action_by_hand_does_not_make_a_standalone_hold_a_drag() {
    let mut f = app_driven_grip();
    let mut tx = f.store.tx();
    tx.edit::<Interaction>(f.row).listeners(EventSet::one(Down).with(Cancel).with(Up));
    tx.commit_into(&mut ChangeSet::default());
    f.touch(Down, 1, 0, 100.0, 80.0);
    f.tick(1_000);
    f.tick(1_300);
    f.touch(Up, 1, 330, 100.0, 80.0);
    assert_eq!(f.app_kinds(f.row), [Down, Cancel]);
}

#[test]
fn a_touch_only_hold_with_automatic_touch_action_still_owns_its_pointer() {
    let mut f = Fx::new();
    with_menu(&mut f);
    f.one(f.row, LongPressConfig::new().pointer_kinds(PointerKinds::TOUCH));
    f.touch(Down, 1, 0, 100.0, 80.0);
    f.tick(1_000);
    f.tick(1_500);
    f.touch(Move, 1, 520, 100.0, 20.0);
    f.touch(Up, 1, 540, 100.0, 20.0);
    assert_eq!(f.app_kinds(f.row), [Down, Cancel]);
    assert_eq!(f.phases(f.row), [(0, P::Began), (0, P::Active), (0, P::End)]);
}

#[test]
fn the_core_context_menu_beats_a_slower_long_press() {
    let mut f = Fx::new();
    with_menu(&mut f);
    f.one(f.row, LongPressConfig::new().min_duration_ms(800));
    f.touch(Down, 1, 0, 100.0, 50.0);
    f.tick(1_000);
    f.tick(1_500);
    assert!(
        f.app
            .iter()
            .any(|(k, n)| *k == InteractionEvent::ContextMenu && *n == f.row),
        "{:?}",
        f.app
    );
    f.tick(1_516);
    assert_eq!(
        f.phases(f.row),
        [(0, P::Began), (0, P::Cancelled)],
        "the menu took the contact"
    );
    f.tick(2_000);
    assert!(f.take().is_empty());
}

#[test]
fn a_pen_long_press_uses_the_touch_slop_and_lifting_early_fails() {
    let mut f = Fx::new();
    f.one(f.canvas, LongPressConfig::new().min_duration_ms(200));
    f.pen(Down, 7, 0, 600.0, 150.0);
    f.pen(Move, 7, 16, 606.0, 150.0);
    f.tick(500);
    f.tick(700);
    let log = f.take();
    let GestureEvent::LongPress(lp) = log.last().unwrap().2 else {
        panic!("{log:?}")
    };
    assert_eq!(
        (lp.common.phase, lp.pointer_type),
        (P::Active, PointerType::Pen)
    );
    f.pen(Up, 7, 300, 606.0, 150.0);
    f.take();
    f.pen(Down, 7, 1_000, 600.0, 150.0);
    f.pen(Up, 7, 1_100, 600.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (0, P::Failed)]);
    assert!(
        f.scene.gesture_demand(1_100).is_idle(),
        "the cancelled deadline demands nothing"
    );
}

#[test]
fn a_two_finger_long_press_needs_both_fingers_at_the_deadline() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        LongPressConfig::new().min_duration_ms(200).min_pointers(2),
    );
    f.touch(Down, 1, 0, 500.0, 150.0);
    f.tick(100);
    f.tick(300);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (0, P::Failed)],
        "one finger at the deadline"
    );
    f.touch(Up, 1, 400, 500.0, 150.0);
    f.touch(Down, 1, 1_000, 500.0, 150.0);
    f.touch(Down, 2, 1_050, 650.0, 150.0);
    f.tick(2_000);
    f.tick(2_200);
    let log = f.take();
    let GestureEvent::LongPress(lp) = log.last().unwrap().2 else {
        panic!("{log:?}")
    };
    assert_eq!((lp.common.phase, lp.common.pointer_count), (P::Active, 2));
}
