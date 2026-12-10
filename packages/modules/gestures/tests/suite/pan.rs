//! Pans: RNGH active / fail offsets against a vertical scroll view, release velocity, deltas,
//! activation after a long-press hold, manual activation and pointer counts.

use nativeview_gestures::{
    GestureEvent, GestureSpec, GestureStateManager, OffsetRange, PanConfig, PanEvent,
};
use nativeview_layout::PointerOutcomeFlags;

use super::fixture::{Cancel, Down, Fx, Move, P, Up};

fn row_swipe() -> PanConfig {
    PanConfig::new()
        .active_offset_x(OffsetRange::symmetric(10.0))
        .fail_offset_y(OffsetRange::symmetric(5.0))
}

fn pans(log: &[(nativeview_abi::NodeId, u16, GestureEvent)]) -> Vec<PanEvent> {
    log.iter()
        .filter_map(|(_, _, e)| {
            if let GestureEvent::Pan(p) = e {
                Some(*p)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn a_vertical_drag_hands_the_row_to_the_scroll_view() {
    let mut f = Fx::new();
    f.one(f.row, row_swipe());
    f.touch(Down, 1, 0, 100.0, 80.0);
    assert_eq!(f.phases(f.row), [(0, P::Began)]);
    f.touch(Move, 1, 16, 100.0, 74.0);
    assert_eq!(
        f.phases(f.row),
        [(0, P::Failed)],
        "6 dp vertically leaves the fail range before the scroll slop"
    );
    f.touch(Move, 1, 32, 100.0, 60.0);
    f.touch(Move, 1, 48, 100.0, 30.0);
    assert!(f.scroll_y() > 0.0, "the list scrolls without lag");
    f.touch(Up, 1, 64, 100.0, 30.0);
    assert!(f.phases(f.row).is_empty(), "the pan never starts");
}

#[test]
fn a_horizontal_drag_claims_the_row_and_keeps_the_list_still() {
    let mut f = Fx::new();
    f.one(f.row, row_swipe());
    f.touch(Down, 1, 0, 100.0, 50.0);
    f.touch(Move, 1, 16, 106.0, 51.0);
    assert_eq!(
        f.phases(f.row),
        [(0, P::Began)],
        "inside the active range: still deciding"
    );
    let r = f.touch(Move, 1, 32, 112.0, 52.0);
    assert!(
        r.outcome.contains(PointerOutcomeFlags::CONSUMED),
        "the pan took the contact: {r:?}"
    );
    assert!(
        f.app_kinds(f.row).contains(&Cancel),
        "the app got pointercancel: {:?}",
        f.app
    );
    let log = f.take();
    let p = pans(&log);
    assert_eq!(
        p.iter().map(|p| p.common.phase).collect::<Vec<_>>(),
        [P::Active]
    );
    assert_eq!((p[0].translation_x, p[0].translation_y), (12.0, 2.0));
    // Vertical travel now moves the pan, never the list (fail offsets no longer apply).
    f.touch(Move, 1, 48, 140.0, 20.0);
    f.touch(Move, 1, 64, 170.0, 0.0);
    assert_eq!(f.scroll_y(), 0.0);
    f.touch(Up, 1, 80, 170.0, 0.0);
    let p = pans(&f.take());
    assert_eq!(
        p.iter().map(|p| p.common.phase).collect::<Vec<_>>(),
        [P::Update, P::Update, P::End]
    );
    let end = p[2];
    assert_eq!((end.translation_x, end.translation_y), (70.0, -50.0));
    assert!(
        end.velocity_x > 1000.0 && end.velocity_y < -500.0,
        "release velocity follows the finger: {end:?}"
    );
    assert!(
        !f.app_kinds(f.row)
            .contains(&nativeview_abi::InteractionEvent::Press),
        "no click after a pan"
    );
}

#[test]
fn deltas_add_up_to_the_translation() {
    let mut f = Fx::new();
    f.one(f.canvas, PanConfig::free());
    f.touch(Down, 1, 0, 500.0, 100.0);
    let end = f.drag(1, 0, [500.0, 100.0], [620.0, 40.0], 12);
    f.touch(Up, 1, end + 8, 620.0, 40.0);
    let p = pans(&f.take());
    let sum = p
        .iter()
        .fold((0.0, 0.0), |(x, y), e| (x + e.delta_x, y + e.delta_y));
    let last = p.last().unwrap();
    assert!(
        (sum.0 - last.translation_x).abs() < 1e-3 && (sum.1 - last.translation_y).abs() < 1e-3,
        "{sum:?} vs {last:?}"
    );
    assert_eq!(last.common.phase, P::End);
    assert!(p.iter().all(|e| e.common.pointer_count == 1));
}

#[test]
fn an_activate_after_long_press_pan_waits_for_the_hold() {
    let mut f = Fx::new();
    f.one(f.canvas, PanConfig::new().activate_after_long_press_ms(300));
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.touch(Move, 1, 16, 520.0, 100.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began), (0, P::Failed)],
        "moving before the hold fails"
    );
    f.touch(Up, 1, 32, 520.0, 100.0);
    f.touch(Down, 1, 100, 500.0, 100.0);
    f.touch(Move, 1, 116, 503.0, 100.0);
    f.tick(1_000);
    f.tick(1_299);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began)],
        "small travel within the slop keeps it waiting"
    );
    f.tick(1_300);
    assert_eq!(f.phases(f.canvas), [(0, P::Active)]);
    f.touch(Move, 1, 1_400, 540.0, 100.0);
    f.touch(Up, 1, 1_420, 540.0, 100.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Update), (0, P::End)]);
}

#[test]
fn a_manual_pan_activates_on_command() {
    let mut f = Fx::new();
    f.one(f.canvas, PanConfig::new().manual_activation(true));
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.drag(1, 0, [500.0, 100.0], [560.0, 100.0], 4);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began)],
        "travel never activates a manual pan"
    );
    let m = GestureStateManager::new(f.commands.clone(), f.canvas, 0);
    assert!(m.activate());
    assert_eq!(
        f.scene.gesture_demand(100),
        nativeview_engine::ext::frame::TickDemand::NextFrame
    );
    f.tick(100);
    assert_eq!(f.phases(f.canvas), [(0, P::Active)]);
    f.touch(Move, 1, 120, 580.0, 100.0);
    assert!(m.end());
    f.tick(140);
    assert_eq!(f.phases(f.canvas), [(0, P::Update), (0, P::End)]);
    f.touch(Up, 1, 160, 580.0, 100.0);
    assert!(f.phases(f.canvas).is_empty());
}

#[test]
fn a_two_finger_pan_waits_for_the_second_finger() {
    let mut f = Fx::new();
    f.one(f.canvas, GestureSpec::pan(PanConfig::new().min_pointers(2)));
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.drag(1, 0, [500.0, 100.0], [540.0, 100.0], 3);
    assert_eq!(f.phases(f.canvas), [(0, P::Began)]);
    f.touch(Down, 2, 60, 640.0, 100.0);
    f.touch(Move, 2, 76, 660.0, 100.0);
    f.touch(Move, 1, 92, 560.0, 100.0);
    let log = f.take();
    let p = pans(&log);
    assert_eq!(
        p.iter()
            .map(|p| (p.common.phase, p.common.pointer_count))
            .collect::<Vec<_>>(),
        [(P::Active, 2), (P::Update, 2)]
    );
    // The second finger re-anchored the centroid: translation counts only real motion.
    assert_eq!(p[1].translation_x, 40.0 + 10.0 + 10.0);
    f.touch(Up, 2, 120, 660.0, 100.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::End)],
        "dropping below two fingers ends it"
    );
}

#[test]
fn a_held_pan_waits_for_its_minimum_contacts() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        PanConfig::free()
            .activate_after_long_press_ms(200)
            .min_pointers(2),
    );
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.tick(0);
    f.tick(200);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Began)],
        "the hold passed with one finger: not yet"
    );
    f.touch(Down, 2, 250, 600.0, 100.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Active)],
        "the second finger completes it"
    );
    f.touch(Move, 1, 266, 520.0, 100.0);
    f.touch(Move, 2, 267, 620.0, 100.0);
    let p = pans(&f.take());
    assert_eq!(p.last().map(|p| p.translation_x), Some(20.0));
}

#[test]
fn the_release_point_is_the_last_movement() {
    let mut f = Fx::new();
    f.one(f.canvas, PanConfig::free());
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.touch(Move, 1, 16, 540.0, 100.0);
    f.take();
    // The lift reports 20 dp further than the last move.
    f.touch(Up, 1, 32, 560.0, 100.0);
    let p = pans(&f.take());
    let [end] = p[..] else { panic!("{p:?}") };
    assert_eq!(end.common.phase, P::End);
    assert_eq!((end.translation_x, end.delta_x), (60.0, 20.0));
    assert!(end.velocity_x > 0.0, "{end:?}");
}

#[test]
fn app_commands_only_drive_manual_recognizers() {
    let mut f = Fx::new();
    f.one(f.canvas, PanConfig::free());
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.take();
    let m = GestureStateManager::new(f.commands.clone(), f.canvas, 0);
    assert!(m.activate() && m.end());
    f.tick(10);
    assert!(
        f.phases(f.canvas).is_empty(),
        "an automatic pan ignores activate / end"
    );
    assert!(m.fail());
    f.tick(20);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Failed)],
        "any recognizer can be failed"
    );
    f.touch(Up, 1, 30, 500.0, 100.0);
    // A manual pan the app begins again starts from where the contact is now.
    f.one(f.canvas, PanConfig::free().manual_activation(true));
    f.touch(Down, 1, 100, 500.0, 100.0);
    f.touch(Move, 1, 116, 530.0, 100.0);
    assert!(m.fail());
    f.tick(120);
    f.take();
    f.touch(Move, 1, 132, 560.0, 100.0);
    assert!(m.begin() && m.activate());
    f.tick(140);
    f.touch(Move, 1, 156, 570.0, 100.0);
    let p = pans(&f.take());
    assert_eq!(
        p.iter()
            .map(|p| (p.common.phase, p.translation_x))
            .collect::<Vec<_>>(),
        [(P::Began, 0.0), (P::Active, 0.0), (P::Update, 10.0)],
        "no travel from before the begin"
    );
}
