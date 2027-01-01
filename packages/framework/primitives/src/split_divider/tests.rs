//! The behavior of a divider as numbers. `SplitPane` and `DockLayout` test it with real events.

use super::*;

const STEP: SplitKey = SplitKey::Step { forward: true };
const BACK: SplitKey = SplitKey::Step { forward: false };
const HOME: SplitKey = SplitKey::Limit { forward: false };
const END: SplitKey = SplitKey::Limit { forward: true };

/// 1000 px, the first side between 200 and 900, both can fold to 44 px.
fn at(ratio: f32, folded: [bool; 2]) -> SplitMetrics {
    let first = match folded {
        [true, _] => 44.0,
        [false, true] => 956.0,
        _ => ratio * 1000.0,
    };
    let second = if folded[1] { 44.0 } else { 1000.0 - first };
    SplitMetrics {
        place: SplitPlace { ratio, folded },
        default_ratio: 0.5,
        min_ratio: 0.2,
        max_ratio: 0.9,
        usable_px: 1000.0,
        side_px: [first, second],
        foldable: [true; 2],
        fold_below_px: folded.map(|folded| if folded { 66.0 } else { 0.0 }),
    }
}

fn open(ratio: f32) -> SplitPlace {
    SplitPlace { ratio, folded: [false; 2] }
}

#[track_caller]
fn assert_place(place: SplitPlace, expected: SplitPlace) {
    assert!((place.ratio - expected.ratio).abs() < 1e-4 && place.folded == expected.folded, "{place:?} is not {expected:?}");
}

#[test]
fn keys_mean_what_people_see() {
    use Orientation::{Horizontal, Vertical};
    for (key, axis, is_rtl, does) in [
        ("ArrowRight", Horizontal, false, Some(STEP)),
        ("ArrowRight", Horizontal, true, Some(BACK)),
        ("ArrowLeft", Horizontal, false, Some(BACK)),
        ("ArrowLeft", Horizontal, true, Some(STEP)),
        ("ArrowUp", Horizontal, false, None),
        ("ArrowDown", Vertical, true, Some(STEP)),
        ("ArrowUp", Vertical, false, Some(BACK)),
        ("ArrowLeft", Vertical, false, None),
        ("Home", Vertical, true, Some(HOME)),
        ("End", Horizontal, true, Some(END)),
        (" ", Horizontal, false, Some(SplitKey::Fold)),
        ("Enter", Vertical, false, Some(SplitKey::Fold)),
        ("Backspace", Vertical, false, Some(SplitKey::Reset)),
        ("Delete", Horizontal, false, Some(SplitKey::Reset)),
        ("Tab", Horizontal, false, None),
        ("Escape", Horizontal, false, None),
    ] {
        assert_eq!(SplitKey::of(key, axis, is_rtl), does, "{key}, {axis:?}, right to left: {is_rtl}");
    }
}

#[test]
fn steps_stop_at_the_limits() {
    let mid = at(0.5, [false; 2]);
    assert_place(mid.after_key(STEP, 16.0), open(0.516));
    assert_place(mid.after_key(BACK, 64.0), open(0.436));
    assert_place(mid.after_key(HOME, 16.0), open(0.2));
    assert_place(mid.after_key(END, 16.0), open(0.9));
    assert_place(at(0.21, [false; 2]).after_key(BACK, 64.0), open(0.2));
    assert_place(at(0.9, [false; 2]).after_key(STEP, 16.0), open(0.9));
    assert_place(at(0.3, [false; 2]).after_key(SplitKey::Reset, 0.0), open(0.5));
}

#[test]
fn a_step_begins_where_a_minimum_holds_the_divider() {
    let held_off = SplitMetrics { place: open(0.1), ..at(0.2, [false; 2]) };
    assert_place(held_off.after_key(STEP, 16.0), open(0.216));
}

#[test]
fn a_step_that_is_no_distance_is_the_default() {
    for px in [0.0, -3.0, f32::NAN, f32::INFINITY] {
        let steps = ResizeSteps { arrow_px: px, shift_px: px };
        assert_eq!((steps.px(false), steps.px(true)), (16.0, 64.0));
    }
    let steps = ResizeSteps { arrow_px: 5.0, shift_px: 50.0 };
    assert_eq!((steps.px(false), steps.px(true)), (5.0, 50.0));
}

#[test]
fn a_folded_side_opens_for_keys_that_make_it_larger() {
    let first = at(0.3, [true, false]);
    for key in [BACK, HOME] {
        assert_eq!(first.after_key(key, 16.0), first.place, "{key:?}");
    }
    assert_place(first.after_key(STEP, 16.0), open(0.3));
    assert_place(first.after_key(END, 16.0), open(0.9));
    assert_place(first.after_key(SplitKey::Reset, 0.0), open(0.5));
    let second = at(0.3, [false, true]);
    for key in [STEP, END] {
        assert_eq!(second.after_key(key, 16.0), second.place, "{key:?}");
    }
    assert_place(second.after_key(BACK, 16.0), open(0.3));
    assert_place(second.after_key(HOME, 16.0), open(0.2));
    // From two folded sides one opens, and the ratio stays for the other one.
    let both = at(0.3, [true; 2]);
    assert_place(both.after_key(HOME, 16.0), SplitPlace { ratio: 0.3, folded: [true, false] });
    assert_place(both.after_key(STEP, 16.0), SplitPlace { ratio: 0.3, folded: [false, true] });
}

#[test]
fn the_fold_key_takes_the_smaller_side_of_those_that_fold() {
    let fold = |ratio, foldable| SplitMetrics { foldable, ..at(ratio, [false; 2]) }.after_key(SplitKey::Fold, 0.0).folded;
    assert_eq!(fold(0.3, [true; 2]), [true, false]);
    assert_eq!(fold(0.5, [true; 2]), [true, false]);
    assert_eq!(fold(0.7, [true; 2]), [false, true]);
    assert_eq!(fold(0.7, [true, false]), [true, false]);
    assert_eq!(fold(0.3, [false; 2]), [false; 2]);
    assert!(!SplitMetrics { foldable: [false; 2], ..at(0.3, [false; 2]) }.can_fold());
    for folded in [[true, false], [false, true], [true; 2]] {
        assert_place(at(0.3, folded).after_key(SplitKey::Fold, 0.0), open(0.3));
    }
}

#[test]
fn a_drag_follows_the_pointer_folds_below_the_threshold_and_opens_on_the_way_back() {
    let held = SplitMetrics { fold_below_px: [120.0, 0.0], ..at(0.5, [false; 2]) };
    assert_place(held.dragged(&held, 130.0), open(0.63));
    assert_place(held.dragged(&held, -370.0), open(0.2));
    assert_place(held.dragged(&held, -380.0), open(0.2));
    let folded = SplitPlace { ratio: 0.5, folded: [true, false] };
    assert_eq!(held.dragged(&held, -381.0), folded);
    let now = SplitMetrics { fold_below_px: [120.0, 0.0], ..at(0.5, [true, false]) };
    assert_eq!(now.dragged(&held, -390.0), folded);
    assert_place(now.dragged(&held, -200.0), open(0.3));
    // Without a threshold nothing folds.
    assert_place(at(0.5, [false; 2]).dragged(&at(0.5, [false; 2]), -900.0), open(0.2));
}

#[test]
fn a_drag_opens_the_folded_side_that_it_makes_larger() {
    let held = at(0.3, [true; 2]);
    assert_eq!(held.dragged(&held, 10.0), held.place, "not from a touch");
    assert_eq!(held.dragged(&held, 250.0), SplitPlace { ratio: 0.3, folded: [false, true] });
    // One that folds to nothing and has no threshold.
    let nothing = SplitMetrics { side_px: [0.0, 1000.0], fold_below_px: [0.0; 2], ..at(0.3, [true, false]) };
    assert_eq!(nothing.dragged(&nothing, -5.0), nothing.place);
    assert_place(nothing.dragged(&nothing, 400.0), open(0.4));
}

#[test]
fn only_one_side_folds_in_a_drag() {
    let held = SplitMetrics { fold_below_px: [600.0, 600.0], ..at(0.5, [false; 2]) };
    assert_eq!(held.dragged(&held, -1.0).folded, [true, false]);
    assert_eq!(held.dragged(&held, 1.0).folded, [false, true]);
}

#[test]
fn a_side_folds_only_when_it_gets_smaller_than_it_was() {
    let held = SplitMetrics { fold_below_px: [600.0, 0.0], ..at(0.3, [false; 2]) };
    assert_place(held.dragged(&held, 0.0), open(0.3));
    assert_place(held.dragged(&held, 10.0), open(0.31));
    let folded = SplitMetrics { fold_below_px: [600.0, 0.0], ..at(0.3, [true, false]) };
    assert_eq!(held.dragged(&held, -10.0), folded.place);
    assert_place(folded.dragged(&held, 10.0), open(0.31));
    // One that was folded before the drag opens at the threshold.
    assert_eq!(folded.dragged(&folded, 500.0), folded.place);
    assert_place(folded.dragged(&folded, 560.0), open(0.604));
}

#[test]
fn a_space_that_changes_during_a_drag_makes_no_jump() {
    let held = at(0.5, [false; 2]);
    let half = SplitMetrics { usable_px: 500.0, side_px: [250.0, 250.0], ..held };
    assert_place(half.dragged(&held, 100.0), open(0.7));
    let none = SplitMetrics { usable_px: 0.0, side_px: [0.0; 2], ..held };
    assert_eq!(none.dragged(&held, 100.0), held.place);
    assert_eq!(none.after_key(STEP, 16.0), held.place);
    assert_eq!(none.snapped(&DEFAULT_SPLIT_DETENTS, 8.0), held.place);
    assert_place(none.after_key(SplitKey::Reset, 0.0), open(0.5));
}

#[test]
fn the_nearest_detent_wins_and_the_tolerance_is_in_pixels() {
    let snap = |ratio, detents: &[f32], tolerance| at(ratio, [false; 2]).snapped(detents, tolerance);
    assert_place(snap(0.507, &DEFAULT_SPLIT_DETENTS, 8.0), open(0.5));
    assert_place(snap(0.509, &DEFAULT_SPLIT_DETENTS, 8.0), open(0.509));
    assert_place(snap(0.498, &[0.48, 0.5], 40.0), open(0.5));
    assert_place(snap(0.25, &[0.1], 200.0), open(0.2));
    for usable in [240.0, 4000.0] {
        let near = |px: f32| {
            let first = usable / 2.0 + px;
            let place = open(first / usable);
            SplitMetrics { place, usable_px: usable, side_px: [first, usable - first], ..at(0.5, [false; 2]) }
                .snapped(&DEFAULT_SPLIT_DETENTS, 8.0)
        };
        assert_place(near(7.0), open(0.5));
        assert_place(near(9.0), open((usable / 2.0 + 9.0) / usable));
    }
    for tolerance in [0.0, -8.0, f32::NAN, f32::INFINITY] {
        assert_place(snap(0.507, &DEFAULT_SPLIT_DETENTS, tolerance), open(0.507));
    }
    let folded = at(0.5, [true, false]);
    assert_eq!(folded.snapped(&[0.044], 8.0), folded.place);
}

#[test]
fn detents_of_the_app_are_ascending_ratios() {
    let odd = vec![0.75, f32::NAN, 0.25, -0.1, 1.5, 0.25, f32::INFINITY];
    assert_eq!(split_detents(Some(odd)), [0.25, 0.75]);
    assert_eq!(split_detents(None), DEFAULT_SPLIT_DETENTS);
    assert!(split_detents(Some(Vec::new())).is_empty());
}

#[test]
fn screen_readers_hear_a_tenth_and_a_range_that_holds_the_value() {
    let values = |metrics: SplitMetrics| (metrics.value_min(), metrics.value_now(), metrics.value_max());
    assert_eq!(values(at(0.516, [false; 2])), (20.0, 51.6, 90.0));
    assert_eq!(values(at(0.5, [true, false])), (4.4, 4.4, 90.0));
    assert_eq!(values(at(0.5, [false, true])), (20.0, 95.6, 95.6));
    let no_space = |folded| values(SplitMetrics { usable_px: 0.0, side_px: [0.0; 2], ..at(0.5, folded) }).1;
    assert_eq!([[false; 2], [true, false], [false, true]].map(no_space), [50.0, 0.0, 100.0]);
}
