//! Taps: single, double (`Exclusive` with a delayed single tap), spacing, slop per device,
//! buttons, duration, and multi-tap waits ended by a contact elsewhere.

use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::tracker::PointerType;
use nativeview_gestures::{
    ButtonMask, GestureEvent, GestureSpec, LongPressConfig, PointerKinds, TapConfig,
};

use super::fixture::{Down, Fx, Move, P, Up};

fn exclusive_double_single(f: &mut Fx) {
    f.one(
        f.canvas,
        GestureSpec::exclusive([
            GestureSpec::tap(TapConfig::new().count(2)),
            GestureSpec::tap(TapConfig::new()),
        ]),
    );
}

#[test]
fn a_single_tap_fires_on_release_without_delay() {
    let mut f = Fx::new();
    f.one(f.canvas, TapConfig::new());
    f.touch(Down, 1, 0, 600.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began)]);
    f.touch(Up, 1, 40, 601.0, 151.0);
    let log = f.take();
    let phases: Vec<_> = log.iter().map(|(_, s, e)| (*s, e.common().phase)).collect();
    assert_eq!(phases, [(0, P::Active), (0, P::End)]);
    let GestureEvent::Tap(t) = log[1].2 else {
        panic!("{log:?}")
    };
    assert_eq!(
        (
            t.tap_count,
            t.pointer_type,
            t.button,
            t.common.x,
            t.common.y
        ),
        (1, PointerType::Touch, 0, 601.0, 151.0)
    );
    assert!(
        f.scene.gesture_demand(40).is_idle(),
        "an unpaired tap waits for nothing"
    );
}

#[test]
fn a_double_tap_beats_the_single_tap_that_waits_for_it() {
    let mut f = Fx::new();
    exclusive_double_single(&mut f);
    f.touch(Down, 1, 0, 600.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (1, P::Began)]);
    f.touch(Up, 1, 50, 600.0, 150.0);
    assert!(
        f.phases(f.canvas).is_empty(),
        "the single tap waits for the double tap to fail"
    );
    f.touch(Down, 1, 150, 605.0, 152.0);
    assert!(f.phases(f.canvas).is_empty());
    f.touch(Up, 1, 200, 605.0, 152.0);
    let log = f.take();
    let phases: Vec<_> = log.iter().map(|(_, s, e)| (*s, e.common().phase)).collect();
    assert_eq!(phases, [(0, P::Active), (1, P::Failed), (0, P::End)]);
    let GestureEvent::Tap(t) = log[2].2 else {
        panic!()
    };
    assert_eq!(t.tap_count, 2);
    assert!(
        f.scene.gesture_demand(200).is_idle(),
        "nothing pending after the double tap"
    );
}

#[test]
fn the_single_tap_fires_when_the_double_tap_window_closes() {
    let mut f = Fx::new();
    exclusive_double_single(&mut f);
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.touch(Up, 1, 50, 600.0, 150.0);
    f.take();
    assert_eq!(
        f.scene.gesture_demand(1_000),
        TickDemand::NextFrame,
        "the window arms on the next frame"
    );
    f.tick(1_000);
    assert_eq!(f.scene.gesture_demand(1_100), TickDemand::AfterMs(200));
    f.tick(1_299);
    assert!(f.phases(f.canvas).is_empty());
    f.tick(1_300);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Failed), (1, P::Active), (1, P::End)]
    );
    assert!(f.scene.gesture_demand(1_300).is_idle());
}

#[test]
fn a_second_tap_too_far_away_starts_a_fresh_sequence() {
    let mut f = Fx::new();
    exclusive_double_single(&mut f);
    f.touch(Down, 1, 0, 450.0, 50.0);
    f.touch(Up, 1, 50, 450.0, 50.0);
    f.take();
    f.touch(Down, 1, 150, 700.0, 250.0);
    // The first tap is a single tap after all; both recognizers begin again on the new contact.
    assert_eq!(
        f.phases(f.canvas),
        [
            (0, P::Failed),
            (1, P::Active),
            (1, P::End),
            (0, P::Began),
            (1, P::Began)
        ]
    );
    f.touch(Up, 1, 200, 700.0, 250.0);
    f.touch(Down, 1, 300, 702.0, 251.0);
    f.touch(Up, 1, 350, 702.0, 251.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Active), (1, P::Failed), (0, P::End)],
        "the new sequence completes"
    );
}

#[test]
fn a_contact_elsewhere_ends_the_double_tap_wait() {
    let mut f = Fx::new();
    exclusive_double_single(&mut f);
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.touch(Up, 1, 50, 600.0, 150.0);
    f.take();
    f.touch(Down, 2, 100, 100.0, 300.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Failed), (1, P::Active), (1, P::End)]
    );
}

#[test]
fn travel_past_the_device_slop_fails_the_tap() {
    let mut f = Fx::new();
    f.one(f.canvas, TapConfig::new());
    // Touch: 8 dp slop. 6 dp of travel is still a tap.
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.touch(Move, 1, 16, 606.0, 150.0);
    f.touch(Up, 1, 32, 606.0, 150.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (0, P::Active), (0, P::End)]
    );
    f.touch(Down, 1, 100, 600.0, 150.0);
    f.touch(Move, 1, 116, 609.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (0, P::Failed)]);
    f.touch(Up, 1, 132, 609.0, 150.0);
    assert!(
        f.phases(f.canvas).is_empty(),
        "a failed tap stays quiet until the next contact"
    );
    // Mouse: 4 px drag slop. 5 px fails what a finger would still tap.
    f.mouse(Down, 0, 200, 600.0, 150.0);
    f.mouse(Move, 0, 216, 605.0, 150.0);
    f.mouse(Up, 0, 232, 605.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (0, P::Failed)]);
    f.mouse(Down, 0, 300, 600.0, 150.0);
    f.mouse(Move, 0, 316, 603.0, 150.0);
    f.mouse(Up, 0, 332, 603.0, 150.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (0, P::Active), (0, P::End)]
    );
}

#[test]
fn buttons_and_device_kinds_filter_contacts() {
    let mut f = Fx::new();
    f.one(f.canvas, TapConfig::new());
    f.mouse(Down, 2, 0, 600.0, 150.0);
    f.mouse(Up, 2, 30, 600.0, 150.0);
    assert!(
        f.phases(f.canvas).is_empty(),
        "the primary-only default ignores a right click"
    );
    f.one(f.canvas, TapConfig::new().buttons(ButtonMask::SECONDARY));
    f.mouse(Down, 0, 100, 600.0, 150.0);
    f.mouse(Up, 0, 130, 600.0, 150.0);
    assert!(
        f.phases(f.canvas).is_empty(),
        "a secondary-button tap ignores the left button"
    );
    f.mouse(Down, 2, 200, 600.0, 150.0);
    f.mouse(Up, 2, 230, 600.0, 150.0);
    let log = f.take();
    let GestureEvent::Tap(t) = log.last().unwrap().2 else {
        panic!("{log:?}")
    };
    assert_eq!(
        (t.common.phase, t.pointer_type, t.button),
        (P::End, PointerType::Mouse, 2)
    );
    f.one(
        f.canvas,
        TapConfig::new().pointer_kinds(PointerKinds::TOUCH),
    );
    f.pen(Down, 5, 300, 600.0, 150.0);
    f.pen(Up, 5, 330, 600.0, 150.0);
    assert!(
        f.phases(f.canvas).is_empty(),
        "a touch-only tap ignores the pen"
    );
    f.touch(Down, 1, 400, 600.0, 150.0);
    f.touch(Up, 1, 430, 600.0, 150.0);
    assert_eq!(f.phases(f.canvas).len(), 3);
}

#[test]
fn a_press_held_too_long_is_no_tap() {
    let mut f = Fx::new();
    f.one(f.canvas, TapConfig::new().max_duration_ms(200));
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.touch(Up, 1, 201, 600.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (0, P::Failed)]);
}

#[test]
fn a_two_finger_tap_needs_both_fingers() {
    let mut f = Fx::new();
    f.one(f.canvas, TapConfig::new().min_pointers(2).max_pointers(2));
    f.touch(Down, 1, 0, 550.0, 150.0);
    f.touch(Up, 1, 40, 550.0, 150.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (0, P::Failed)],
        "one finger is not enough"
    );
    f.touch(Down, 1, 100, 550.0, 150.0);
    f.touch(Down, 2, 110, 650.0, 150.0);
    f.touch(Up, 1, 140, 550.0, 150.0);
    f.touch(Up, 2, 150, 650.0, 150.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (0, P::Active), (0, P::End)]
    );
    f.touch(Down, 1, 200, 550.0, 150.0);
    f.touch(Down, 2, 205, 600.0, 150.0);
    f.touch(Down, 3, 210, 650.0, 150.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (0, P::Failed)],
        "three fingers are too many"
    );
}

/// The single tap's `End` once the double tap gives up on tap 2.
fn delayed_single_tap(log: &[(nativeview_store::NodeId, u16, GestureEvent)]) -> TapEventView {
    let ends: Vec<_> = log
        .iter()
        .filter_map(|(_, s, e)| match e {
            GestureEvent::Tap(t) if *s == 1 && t.common.phase == P::End => Some(*t),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 1, "one delayed single tap: {log:?}");
    let t = ends[0];
    TapEventView {
        count: t.tap_count,
        pointers: t.common.pointer_count,
        at_ms: t.common.timestamp.0 / 1_000,
        pos: [t.common.x, t.common.y],
    }
}

#[derive(Debug, PartialEq)]
struct TapEventView {
    count: u32,
    pointers: u8,
    at_ms: u64,
    pos: [f32; 2],
}

#[test]
fn a_completed_single_tap_takes_no_contact_while_it_waits() {
    let first = TapEventView {
        count: 1,
        pointers: 0,
        at_ms: 50,
        pos: [600.0, 150.0],
    };
    // Tap 2 lands close by, then drags: the double tap fails, the waiting single tap fires as
    // tap 1 (the drag is not its contact).
    let mut f = Fx::new();
    exclusive_double_single(&mut f);
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.touch(Up, 1, 50, 600.0, 150.0);
    f.take();
    f.touch(Down, 1, 150, 604.0, 150.0);
    assert!(f.phases(f.canvas).is_empty());
    f.touch(Move, 1, 166, 640.0, 150.0);
    let log = f.take();
    let phases: Vec<_> = log.iter().map(|(_, s, e)| (*s, e.common().phase)).collect();
    assert_eq!(phases, [(0, P::Failed), (1, P::Active), (1, P::End)]);
    assert_eq!(delayed_single_tap(&log), first);
    f.touch(Up, 1, 200, 640.0, 150.0);
    assert!(f.phases(f.canvas).is_empty(), "the drag stays nobody's tap");
    // Tap 2 lands far away: same single tap, then a fresh sequence on the new contact.
    let mut f = Fx::new();
    exclusive_double_single(&mut f);
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.touch(Up, 1, 50, 600.0, 150.0);
    f.take();
    f.touch(Down, 1, 150, 700.0, 250.0);
    let log = f.take();
    assert_eq!(delayed_single_tap(&log), first);
}

#[test]
fn a_held_tap_fails_on_time_and_unblocks_the_long_press() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        GestureSpec::exclusive([
            GestureSpec::tap(TapConfig::new().max_duration_ms(300)),
            GestureSpec::long_press(LongPressConfig::new().min_duration_ms(200)),
        ]),
    );
    f.touch(Down, 1, 0, 600.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (1, P::Began)]);
    f.tick(0);
    f.tick(200);
    assert!(
        f.phases(f.canvas).is_empty(),
        "the long press waits for the tap"
    );
    f.tick(300);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Failed), (1, P::Active)],
        "the tap's time is up while the finger is still down"
    );
    f.touch(Up, 1, 400, 600.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(1, P::End)]);
}

#[test]
fn a_multi_tap_continues_only_with_the_same_device_and_button() {
    let mut f = Fx::new();
    f.one(f.canvas, TapConfig::new().count(2));
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.touch(Up, 1, 40, 600.0, 150.0);
    f.take();
    f.mouse(Down, 0, 100, 600.0, 150.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Failed), (0, P::Began)],
        "a mouse click does not continue a finger's double tap"
    );
    f.mouse(Up, 0, 130, 600.0, 150.0);
    f.take();
    let mut f = Fx::new();
    f.one(
        f.canvas,
        TapConfig::new()
            .count(2)
            .buttons(ButtonMask::PRIMARY.union(ButtonMask::SECONDARY)),
    );
    f.mouse(Down, 0, 0, 600.0, 150.0);
    f.mouse(Up, 0, 30, 600.0, 150.0);
    f.take();
    f.mouse(Down, 2, 100, 600.0, 150.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Failed), (0, P::Began)],
        "nor does another button"
    );
    f.mouse(Up, 2, 130, 600.0, 150.0);
    f.mouse(Down, 2, 200, 600.0, 150.0);
    f.mouse(Up, 2, 230, 600.0, 150.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Active), (0, P::End)],
        "two right clicks are a double tap"
    );
}
