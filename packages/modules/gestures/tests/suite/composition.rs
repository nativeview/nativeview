//! Same-node composition (`Sequenced`, `Race`) and tree priority across nested nodes.

use nativeview_gestures::{
    ButtonMask, GestureSpec, LongPressConfig, NodeGestures, PanConfig, TapConfig,
};

use super::fixture::{Down, Fx, Move, P, Up};

fn hold_then_drag() -> GestureSpec {
    GestureSpec::sequenced([
        GestureSpec::long_press(LongPressConfig::new().min_duration_ms(300)),
        GestureSpec::pan(PanConfig::free()),
    ])
}

#[test]
fn sequenced_long_press_then_pan_continues_on_the_same_finger() {
    let mut f = Fx::new();
    f.one(f.canvas, hold_then_drag());
    f.touch(Down, 1, 0, 500.0, 100.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began)],
        "the pan waits for the long press"
    );
    f.tick(1_000);
    f.tick(1_300);
    let log = f.take();
    let phases: Vec<_> = log.iter().map(|(_, s, e)| (*s, e.common().phase)).collect();
    assert_eq!(
        phases,
        [(0, P::Active), (1, P::Began)],
        "no finger lift needed"
    );
    assert_eq!(
        log[0].2.common().timestamp.0,
        300_000,
        "the long press reports the event time of its deadline"
    );
    f.drag(1, 1_310, [500.0, 100.0], [500.0, 160.0], 4);
    let phases = f.phases(f.canvas);
    assert_eq!(phases.first(), Some(&(1, P::Active)), "{phases:?}");
    assert!(phases[1..].iter().all(|&p| p == (1, P::Update)));
    f.touch(Up, 1, 1_400, 500.0, 160.0);
    assert_eq!(f.phases(f.canvas), [(0, P::End), (1, P::End)]);
    // The sequence starts over: the next contact needs the hold again.
    f.touch(Down, 1, 2_000, 500.0, 100.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began)]);
}

#[test]
fn moving_before_the_hold_fails_the_long_press_and_never_begins_the_pan() {
    let mut f = Fx::new();
    f.one(f.canvas, hold_then_drag());
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.touch(Move, 1, 100, 520.0, 100.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (0, P::Failed)]);
    f.tick(1_000);
    f.tick(1_400);
    f.drag(1, 1_400, [520.0, 100.0], [600.0, 100.0], 4);
    f.touch(Up, 1, 1_500, 600.0, 100.0);
    assert!(f.phases(f.canvas).is_empty());
    assert!(f.scene.gesture_demand(1_500).is_idle());
}

#[test]
fn race_lets_the_first_activation_win() {
    let mut f = Fx::new();
    let race = || {
        GestureSpec::race([
            GestureSpec::pan(PanConfig::free()),
            GestureSpec::long_press(LongPressConfig::new().min_duration_ms(300)),
        ])
    };
    f.one(f.canvas, race());
    f.touch(Down, 1, 0, 500.0, 100.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (1, P::Began)]);
    f.touch(Move, 1, 16, 520.0, 100.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Active), (1, P::Failed)]);
    f.touch(Up, 1, 32, 520.0, 100.0);
    f.take();
    f.touch(Down, 1, 100, 500.0, 100.0);
    f.tick(1_000);
    f.tick(1_300);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (1, P::Began), (1, P::Active), (0, P::Failed)]
    );
    f.drag(1, 1_300, [500.0, 100.0], [560.0, 100.0], 3);
    assert!(f.phases(f.canvas).is_empty(), "the losing pan stays out");
}

#[test]
fn sequenced_tap_then_pan_takes_a_second_contact_within_the_window() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        GestureSpec::sequenced([
            GestureSpec::tap(TapConfig::new()),
            GestureSpec::pan(PanConfig::free()),
        ]),
    );
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.touch(Up, 1, 40, 500.0, 100.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (0, P::Active), (0, P::End)]
    );
    assert!(
        !f.scene.gesture_demand(40).is_idle(),
        "the completed tap keeps the next step open for the window"
    );
    f.touch(Down, 1, 150, 502.0, 100.0);
    assert_eq!(
        f.phases(f.canvas),
        [(1, P::Began)],
        "the completed tap step does not restart while the sequence runs"
    );
    f.drag(1, 150, [502.0, 100.0], [502.0, 200.0], 4);
    let phases = f.phases(f.canvas);
    assert_eq!(phases.first(), Some(&(1, P::Active)), "{phases:?}");
    f.touch(Up, 1, 300, 502.0, 200.0);
    assert_eq!(f.phases(f.canvas), [(1, P::End)]);
    // After the window the pan needs a new tap first.
    f.touch(Down, 1, 400, 500.0, 100.0);
    f.touch(Up, 1, 430, 500.0, 100.0);
    f.take();
    f.tick(5_000);
    f.tick(5_300);
    f.touch(Down, 1, 6_000, 500.0, 100.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Began)]);
}

#[test]
fn the_innermost_pan_wins_by_default() {
    let mut f = Fx::new();
    f.one(f.outer, PanConfig::free());
    f.one(f.inner, PanConfig::free());
    f.touch(Down, 1, 0, 500.0, 400.0);
    f.touch(Move, 1, 16, 530.0, 400.0);
    let log = f.take();
    let inner: Vec<_> = log
        .iter()
        .filter(|(n, ..)| *n == f.inner)
        .map(|(_, s, e)| (*s, e.common().phase))
        .collect();
    assert_eq!(inner, [(0, P::Began), (0, P::Active)]);
    assert!(
        log.iter()
            .any(|(n, _, e)| *n == f.outer && e.common().phase == P::Failed),
        "the outer pan lost: {log:?}"
    );
}

#[test]
fn a_high_priority_ancestor_pre_empts_its_descendants() {
    let mut f = Fx::new();
    f.set(
        f.outer,
        NodeGestures::new().high_priority_gesture(PanConfig::new().min_distance_dp(30.0)),
    );
    f.one(f.inner, PanConfig::new().min_distance_dp(5.0));
    f.touch(Down, 1, 0, 500.0, 400.0);
    f.take();
    f.touch(Move, 1, 16, 510.0, 400.0);
    assert!(
        f.take().is_empty(),
        "the inner pan is ready but waits for the high-priority one"
    );
    f.touch(Move, 1, 32, 540.0, 400.0);
    let log = f.take();
    let phases: Vec<_> = log
        .iter()
        .map(|(n, s, e)| (*n == f.outer, *s, e.common().phase))
        .collect();
    assert_eq!(phases, [(true, 0, P::Active), (false, 0, P::Failed)]);
}

#[test]
fn a_waiting_descendant_activates_once_the_high_priority_ancestor_fails() {
    let mut f = Fx::new();
    let vertical_only = PanConfig::vertical();
    f.set(
        f.outer,
        NodeGestures::new().high_priority_gesture(vertical_only),
    );
    f.one(f.inner, PanConfig::new().min_distance_dp(5.0));
    f.touch(Down, 1, 0, 500.0, 400.0);
    f.take();
    f.touch(Move, 1, 16, 506.0, 400.0);
    assert!(f.take().is_empty());
    // 11 dp horizontally leaves the outer pan's fail range: it fails, the inner one goes.
    f.touch(Move, 1, 32, 511.0, 400.0);
    let log = f.take();
    let phases: Vec<_> = log
        .iter()
        .map(|(n, s, e)| (*n == f.outer, *s, e.common().phase))
        .collect();
    assert_eq!(phases, [(true, 0, P::Failed), (false, 0, P::Active)]);
}

#[test]
fn simultaneous_tree_gestures_coexist_across_nodes() {
    let mut f = Fx::new();
    f.set(
        f.outer,
        NodeGestures::new().simultaneous_gesture(PanConfig::free()),
    );
    f.one(f.inner, PanConfig::free());
    f.touch(Down, 1, 0, 500.0, 400.0);
    f.touch(Move, 1, 16, 530.0, 400.0);
    let log = f.take();
    let active: Vec<_> = log
        .iter()
        .filter(|(.., e)| e.common().phase == P::Active)
        .map(|(n, ..)| *n)
        .collect();
    assert_eq!(active, [f.inner, f.outer]);
}

#[test]
fn a_sequence_hands_over_only_contacts_the_next_step_accepts() {
    let hold = || {
        GestureSpec::long_press(
            LongPressConfig::new()
                .min_duration_ms(200)
                .buttons(ButtonMask::SECONDARY),
        )
    };
    // A right-button hold unlocks a primary-button pan: the held button is not its button.
    let mut f = Fx::new();
    f.one(
        f.canvas,
        GestureSpec::sequenced([hold(), GestureSpec::pan(PanConfig::free())]),
    );
    f.mouse(Down, 2, 0, 600.0, 150.0);
    f.tick(0);
    f.tick(200);
    assert_eq!(f.phases(f.canvas), [(0, P::Began), (0, P::Active)]);
    f.mouse(Move, 2, 216, 640.0, 150.0);
    f.mouse(Up, 2, 232, 640.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::End)], "the pan never starts");
    // With the right button accepted, the pan takes the held contact over.
    let mut f = Fx::new();
    f.one(
        f.canvas,
        GestureSpec::sequenced([
            hold(),
            GestureSpec::pan(PanConfig::free().buttons(ButtonMask::SECONDARY)),
        ]),
    );
    f.mouse(Down, 2, 0, 600.0, 150.0);
    f.tick(0);
    f.tick(200);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (0, P::Active), (1, P::Began)]
    );
    f.mouse(Move, 2, 216, 640.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(1, P::Active)]);
}
