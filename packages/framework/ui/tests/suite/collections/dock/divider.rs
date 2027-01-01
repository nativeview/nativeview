//! Dividers: detents, pixel tolerance, Alt, the way back, folding by a drag, keys, and right-to-left.

use nativeview_abi::InteractionEvent::{PointerCancel, PointerDown, PointerMove, PointerUp};

use super::*;

const ALT: EventFlags = EventFlags::from_modifiers(false, false, false, true, false);

impl Dock {
    /// Takes divider 1 along `xs` without letting go.
    fn hold(&mut self, xs: &[f32]) {
        self.pointer("d-divider-1", PointerDown, xs[0], 300.0, EventFlags::EMPTY);
        for &x in &xs[1..] {
            self.pointer("d-divider-1", PointerMove, x, 300.0, EventFlags::EMPTY);
        }
    }

    fn drag(&mut self, xs: &[f32], release: EventFlags) {
        self.hold(xs);
        self.pointer("d-divider-1", PointerUp, xs[xs.len() - 1], 300.0, release);
    }

    #[track_caller]
    fn assert_ratio(&mut self, ratio: f32) {
        let now = self.ratio();
        assert!((now - ratio).abs() < 1e-3, "{now} is not {ratio}");
    }
}

fn folding() -> Dock {
    let mut tree = two();
    let constraints = DockSizeConstraints::min_size(200.0, 0.0).with_collapse_threshold_px(120.0);
    tree.set_group_constraints(DockGroupId(1), constraints);
    Dock::new(tree)
}

#[test]
fn a_divider_follows_the_pointer_and_snaps_within_eight_pixels_when_it_is_let_go() {
    let mut d = Dock::new(two());
    d.hold(&[500.0, 560.0]);
    d.assert_ratio(0.56);
    d.pointer("d-divider-1", PointerMove, 743.0, 300.0, EventFlags::EMPTY);
    d.assert_ratio(0.743);
    d.pointer("d-divider-1", PointerUp, 743.0, 300.0, EventFlags::EMPTY);
    d.assert_ratio(0.75);
    assert_eq!(d.take_actions().last(), Some(&DockAction::Resized { split: DockSplitId(1), ratio: 0.75 }));
    d.drag(&[500.0, 491.0], EventFlags::EMPTY);
    d.assert_ratio(0.741);
    d.drag(&[500.0, 505.0], ALT);
    d.assert_ratio(0.746);
    assert!(d.mounts.borrow().values().all(|&mounts| mounts == 1));
}

#[test]
fn detents_of_the_app_replace_the_quarters_and_an_empty_list_has_none() {
    let mut d = Dock::with(two(), Options { detents: Some(vec![0.6, f32::NAN, 0.3]), ..Options::default() });
    d.drag(&[500.0, 595.0], EventFlags::EMPTY);
    d.assert_ratio(0.6);
    let mut free = Dock::with(two(), Options { detents: Some(Vec::new()), ..Options::default() });
    free.drag(&[500.0, 747.0], EventFlags::EMPTY);
    free.assert_ratio(0.747);
}

#[test]
fn a_double_click_and_delete_bring_back_the_first_ratio_but_not_after_a_drag() {
    let mut d = Dock::new(split(LEFT, 0.3, group(&["a"]), group(&["b"])));
    d.drag(&[300.0, 420.0], EventFlags::EMPTY);
    d.assert_ratio(0.42);
    d.press("d-divider-1", 2);
    d.assert_ratio(0.42);
    d.pointer("d-divider-1", PointerDown, 420.0, 300.0, EventFlags::EMPTY);
    d.pointer("d-divider-1", PointerUp, 420.0, 300.0, EventFlags::EMPTY);
    d.press("d-divider-1", 1);
    d.assert_ratio(0.42);
    d.press("d-divider-1", 2);
    d.assert_ratio(0.3);
    for key in ["Delete", "Backspace"] {
        assert!(d.key("d-divider-1", "ArrowRight"));
        d.assert_ratio(0.316);
        assert!(d.key("d-divider-1", key));
        d.assert_ratio(0.3);
    }
}

#[test]
fn escape_and_a_lost_pointer_put_a_held_divider_back() {
    let mut d = folding();
    d.hold(&[500.0, 700.0]);
    assert!(d.key("d-divider-1", "Escape"));
    d.assert_ratio(0.5);
    d.pointer("d-divider-1", PointerMove, 650.0, 300.0, EventFlags::EMPTY);
    d.assert_ratio(0.5);
    d.pointer("d-divider-1", PointerUp, 650.0, 300.0, EventFlags::EMPTY);
    d.assert_ratio(0.5);
    d.hold(&[500.0, 50.0]);
    assert!(d.run(|dock| dock.is_group_collapsed(DockGroupId(1))));
    d.pointer("d-divider-1", PointerCancel, 50.0, 300.0, EventFlags::EMPTY);
    assert!(!d.run(|dock| dock.is_group_collapsed(DockGroupId(1))));
    d.assert_ratio(0.5);
}

#[test]
fn below_the_threshold_a_drag_folds_the_side_and_on_the_way_back_opens_it() {
    let mut d = folding();
    d.hold(&[500.0, 250.0]);
    d.assert_rect("d-panel-1-0", [0.0, d.header(), 250.0, HEIGHT - d.header()]);
    d.pointer("d-divider-1", PointerMove, 130.0, 300.0, EventFlags::EMPTY);
    d.assert_rect("d-panel-1-0", [0.0, d.header(), 200.0, HEIGHT - d.header()]);
    d.pointer("d-divider-1", PointerMove, 110.0, 300.0, EventFlags::EMPTY);
    assert_eq!(d.rect("d-panel-1-0"), None);
    d.assert_rect("d-group-1", [0.0, 0.0, SPINE, HEIGHT]);
    d.pointer("d-divider-1", PointerMove, 300.0, 300.0, EventFlags::EMPTY);
    d.assert_rect("d-panel-1-0", [0.0, d.header(), 300.0, HEIGHT - d.header()]);
    d.pointer("d-divider-1", PointerMove, 60.0, 300.0, EventFlags::EMPTY);
    d.pointer("d-divider-1", PointerUp, 60.0, 300.0, EventFlags::EMPTY);
    let folds: Vec<_> = d.take_actions().into_iter().filter(|a| matches!(a, DockAction::Collapsed { .. })).collect();
    let fold = |collapsed| DockAction::Collapsed { group: DockGroupId(1), collapsed };
    assert_eq!(folds, [fold(true), fold(false), fold(true)]);

    // Opened by its spine, it has the size from before the drag.
    d.press("d-spine-1", 1);
    d.assert_rect("d-panel-1-0", [0.0, d.header(), 500.0, HEIGHT - d.header()]);
    assert_eq!(d.mounts.borrow()["a"], 1);
}

#[test]
fn a_drag_opens_a_folded_side_and_keys_do_too() {
    let mut d = Dock::new(two());
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    d.hold(&[47.0, 55.0]);
    assert!(d.run(|dock| dock.is_group_collapsed(DockGroupId(1))), "not from a touch");
    d.pointer("d-divider-1", PointerMove, 353.0, 300.0, EventFlags::EMPTY);
    d.assert_ratio(0.35);
    d.pointer("d-divider-1", PointerUp, 353.0, 300.0, EventFlags::EMPTY);

    assert!(d.run(|dock| dock.collapse_group(DockGroupId(2))));
    assert!(d.key("d-divider-1", "ArrowRight"));
    assert!(d.run(|dock| dock.is_group_collapsed(DockGroupId(2))), "it cannot get smaller");
    assert!(d.key("d-divider-1", "ArrowLeft"));
    assert!(!d.run(|dock| dock.is_group_collapsed(DockGroupId(2))));
    d.assert_ratio(0.35);

    // From two spines, the one that the drag makes larger opens.
    d.run(|dock| (dock.collapse_group(DockGroupId(1)), dock.collapse_group(DockGroupId(2))));
    d.hold(&[47.0, 300.0]);
    let folded = d.run(|dock| [1, 2].map(|group| dock.is_group_collapsed(DockGroupId(group))));
    assert_eq!(folded, [false, true]);
}

#[test]
fn keys_step_by_pixels_and_stop_at_the_limits() {
    let mut d = folding();
    assert!(d.key("d-divider-1", "ArrowRight"));
    d.assert_ratio(0.516);
    assert!(d.key_with("d-divider-1", "ArrowRight", SHIFT));
    d.assert_ratio(0.58);
    assert!(d.key_with("d-divider-1", "ArrowLeft", SHIFT));
    d.assert_ratio(0.516);
    assert!(d.key("d-divider-1", "Home"));
    d.assert_ratio(0.2);
    assert!(d.key("d-divider-1", "ArrowLeft"));
    d.assert_ratio(0.2);
    assert!(!d.run(|dock| dock.is_group_collapsed(DockGroupId(1))), "an arrow does not fold");
    assert!(d.key("d-divider-1", "End"));
    d.assert_ratio(0.9);
    assert!(d.key_with("d-divider-1", "ArrowRight", SHIFT));
    d.assert_ratio(0.9);
    assert!(!d.key_with("d-divider-1", "ArrowLeft", ALT));
    assert!(!d.key("d-divider-1", "ArrowUp"), "the other axis");

    let mut column = Dock::new(split(DOWN, 0.5, group(&["a"]), group(&["b"])));
    assert!(column.key("d-divider-1", "ArrowDown"));
    column.assert_ratio(316.0 / 600.0);
    assert!(column.key_with("d-divider-1", "ArrowUp", SHIFT));
    column.assert_ratio(252.0 / 600.0);
    assert!(!column.key("d-divider-1", "ArrowLeft"));
}

#[test]
fn a_step_is_the_same_distance_at_every_size_and_the_app_can_choose_it() {
    for width in [406.0, 4006.0] {
        let mut d = Dock::new(two());
        d.resize(width, HEIGHT);
        assert!(d.key("d-divider-1", "ArrowRight"));
        d.assert_rect("d-divider-1", [(width - 6.0) / 2.0 + 16.0, 0.0, 6.0, HEIGHT]);
    }
    let steps = ResizeSteps { arrow_px: 1.0, shift_px: 100.0 };
    let mut d = Dock::with(two(), Options { steps, ..Options::default() });
    assert!(d.key("d-divider-1", "ArrowRight"));
    d.assert_ratio(0.501);
    assert!(d.key_with("d-divider-1", "ArrowRight", SHIFT));
    d.assert_ratio(0.601);
}

#[test]
fn enter_and_space_fold_the_smaller_side_and_open_it_again() {
    let folds = |d: &mut Dock| d.run(|dock| [1, 2].map(|group| dock.is_group_collapsed(DockGroupId(group))));
    for (ratio, folded) in [(0.3, [true, false]), (0.5, [true, false]), (0.7, [false, true])] {
        for key in ["Enter", " "] {
            let mut d = Dock::new(split(LEFT, ratio, group(&["a"]), group(&["b"])));
            assert!(d.key("d-divider-1", key));
            assert_eq!(folds(&mut d), folded, "{ratio}");
            assert!(d.key_with("d-divider-1", key, EventFlags::from_modifiers(false, false, false, false, true)));
            assert_eq!(folds(&mut d), folded, "a key that is held down does not flicker");
            assert!(d.key("d-divider-1", key));
            assert_eq!(folds(&mut d), [false, false]);
            d.assert_ratio(ratio);
            let group = DockGroupId(if folded[0] { 1 } else { 2 });
            let fold = |collapsed| DockAction::Collapsed { group, collapsed };
            assert_eq!(d.take_actions(), [fold(true), fold(false)]);
            assert!(d.mounts.borrow().values().all(|&mounts| mounts == 1));
        }
    }
    // A side of several groups folds as a whole. What somebody folded on the other side opens first.
    let mut d = Dock::new(split(LEFT, 0.7, group(&["a"]), split(DOWN, 0.5, group(&["b"]), group(&["c"]))));
    assert!(d.key("d-divider-1", "Enter"));
    assert!(d.run(|dock| dock.is_group_collapsed(DockGroupId(2)) && dock.is_group_collapsed(DockGroupId(3))));
    assert!(d.key("d-divider-1", "Enter"));
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    assert!(d.key("d-divider-1", "Enter"));
    assert!(!d.run(|dock| dock.is_group_collapsed(DockGroupId(1))));
}

#[test]
fn home_and_end_open_a_folded_side_only_to_make_it_larger() {
    let mut d = Dock::new(split(LEFT, 0.4, group(&["a"]), group(&["b"])));
    let is_folded = |d: &mut Dock, group| d.run(|dock| dock.is_group_collapsed(DockGroupId(group)));
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    assert!(d.key("d-divider-1", "Home"));
    assert!(is_folded(&mut d, 1), "it is smaller already");
    assert!(d.key("d-divider-1", "End"));
    assert!(!is_folded(&mut d, 1));
    d.assert_ratio(0.9);

    // From two spines, the key opens one, and the other one keeps the size it had.
    assert!(d.run(|dock| dock.set_split_ratio(DockSplitId(1), 0.4)));
    d.run(|dock| (dock.collapse_group(DockGroupId(1)), dock.collapse_group(DockGroupId(2))));
    assert!(d.key("d-divider-1", "Home"));
    assert!(is_folded(&mut d, 1) && !is_folded(&mut d, 2));
    d.assert_ratio(0.4);
}

#[test]
fn a_folded_side_opens_within_the_limits_that_it_has_open() {
    // Two groups with a minimum of 200 each, folded together.
    let mut tree = split(LEFT, 0.5, split(LEFT, 0.5, group(&["a"]), group(&["b"])), group(&["c"]));
    for group in [1, 2] {
        tree.set_group_constraints(DockGroupId(group), DockSizeConstraints::min_size(200.0, 0.0));
        assert!(tree.collapse_group(DockGroupId(group)));
    }
    let mut d = Dock::new(tree);
    let limits = d.run(|dock| dock.geometry().split(DockSplitId(1)).map(|s| (s.min_ratio, s.max_ratio))).expect("split");
    assert!((limits.0 - 0.406).abs() < 1e-3 && (limits.1 - 0.9).abs() < 1e-3, "{limits:?}");
    assert!(d.key("d-divider-1", "End"));
    d.assert_ratio(0.9);
}

#[test]
fn a_divider_says_where_it_is_and_what_is_folded() {
    let mut d = Dock::new(two());
    assert!(d.key("d-divider-1", "ArrowRight"));
    let page = super::chrome::html(&d);
    assert!(page.contains("aria-valuenow=\"51.6\"") && page.contains("aria-valuetext=\"51.6%\""), "{page}");
    assert!(d.key("d-divider-1", "Enter"));
    let page = super::chrome::html(&d);
    assert!(page.contains("aria-valuetext=\"Collapsed: B · C\""), "{page}");
}

#[test]
fn from_right_to_left_the_first_side_is_on_the_right_and_grows_to_the_left() {
    let mut d = Dock::with(split(LEFT, 0.3, group(&["a"]), group(&["b"])), Options { rtl: true, ..Options::default() });
    d.assert_rect("d-panel-1-0", [706.0, d.header(), 300.0, HEIGHT - d.header()]);
    d.assert_rect("d-divider-1", [700.0, 0.0, 6.0, HEIGHT]);
    d.assert_rect("d-panel-2-0", [0.0, d.header(), 700.0, HEIGHT - d.header()]);
    d.drag(&[700.0, 600.0], EventFlags::EMPTY);
    d.assert_ratio(0.4);
    assert!(d.key("d-divider-1", "ArrowRight"));
    d.assert_ratio(0.384);
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    d.assert_rect("d-group-1", [WIDTH - SPINE, 0.0, SPINE, HEIGHT]);
}

#[test]
fn a_dock_that_changes_its_size_during_a_drag_does_not_jump() {
    let mut d = Dock::new(two());
    d.hold(&[500.0, 600.0]);
    d.assert_ratio(0.6);
    d.resize(506.0, HEIGHT);
    d.pointer("d-divider-1", PointerMove, 600.0, 300.0, EventFlags::EMPTY);
    d.assert_ratio(0.7);
    d.resize(0.0, 0.0);
    d.pointer("d-divider-1", PointerMove, 610.0, 300.0, EventFlags::EMPTY);
    d.assert_ratio(0.7);
}

#[test]
fn what_is_folded_has_its_name_from_the_panels_that_are_there_now() {
    let mut d = Dock::new(two());
    let says = |d: &Dock, text: &str| super::chrome::html(d).contains(&format!("aria-valuetext=\"{text}\""));
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(2))));
    assert!(says(&d, "Collapsed: B · C"));
    assert!(d.run(|dock| dock.close_panel(&id("c"))));
    assert!(says(&d, "Collapsed: B"));

    // The app exchanges what is folded in one step, and no size changes.
    let mut d = Dock::new(two());
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    assert!(says(&d, "Collapsed: A"));
    d.run(|dock| {
        nativeview_reactive::batch(|| dock.swap_panels(&id("c"), &id("a")) && dock.collapse_group(DockGroupId(1)))
    });
    assert!(says(&d, "Collapsed: C"));
}

/// `(a / x) | b`, where `x` is folded, and a drag folds the left side below 90 px.
fn partly_folded() -> Dock {
    let mut tree = split(LEFT, 0.3, split(DOWN, 0.5, group(&["a"]), group(&["x"])), group(&["b"]));
    for group in [1, 2] {
        tree.set_group_constraints(DockGroupId(group), DockSizeConstraints::NONE.with_collapse_threshold_px(90.0));
    }
    assert!(tree.collapse_group(DockGroupId(2)));
    Dock::new(tree)
}

#[test]
fn a_side_that_was_partly_folded_opens_as_it_was() {
    let both = |d: &mut Dock| d.run(|dock| [1, 2].map(|group| dock.is_group_collapsed(DockGroupId(group))));
    for way in ["Enter", "ArrowRight", "Escape", "the pointer"] {
        let mut d = partly_folded();
        let before = d.run(|dock| dock.snapshot());
        if way == "Escape" || way == "the pointer" {
            d.hold(&[300.0, 40.0]);
        } else {
            assert!(d.key("d-divider-1", "Enter"));
        }
        assert_eq!(both(&mut d), [true; 2], "{way}");
        if way == "the pointer" {
            d.pointer("d-divider-1", PointerMove, 300.0, 300.0, EventFlags::EMPTY);
        } else {
            assert!(d.key("d-divider-1", way));
        }
        assert_eq!(d.run(|dock| dock.snapshot()), before, "{way}");
        let fold = |collapsed| DockAction::Collapsed { group: DockGroupId(1), collapsed };
        assert_eq!(d.take_actions(), [fold(true), fold(false)], "{way}");
    }

    // A group that somebody opens and folds in between is not what it was.
    let mut d = partly_folded();
    assert!(d.key("d-divider-1", "Enter"));
    assert!(d.run(|dock| dock.uncollapse_group(DockGroupId(2)) && dock.uncollapse_group(DockGroupId(1))));
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1)) && dock.collapse_group(DockGroupId(2))));
    assert!(d.key("d-divider-1", "Enter"));
    assert_eq!(both(&mut d), [false; 2]);
}

/// Escape also folds a side again that the drag has opened.
#[test]
fn a_drag_that_opens_a_side_and_is_given_up_leaves_it_folded_as_it_was() {
    let mut d = partly_folded();
    assert!(d.key("d-divider-1", "Enter"));
    let before = d.run(|dock| dock.snapshot());
    d.hold(&[47.0, 300.0]);
    assert!(!d.run(|dock| dock.is_group_collapsed(DockGroupId(1))));
    assert!(d.run(|dock| dock.is_group_collapsed(DockGroupId(2))));
    assert!(d.key("d-divider-1", "Escape"));
    assert_eq!(d.run(|dock| dock.snapshot()), before);
    assert!(d.key("d-divider-1", "Enter"));
    assert!(d.run(|dock| !dock.is_group_collapsed(DockGroupId(1)) && dock.is_group_collapsed(DockGroupId(2))));
}

#[test]
fn a_key_moves_a_divider_from_where_people_see_it() {
    let mut tree = split(LEFT, 0.1, group(&["a"]), group(&["b"]));
    tree.set_group_constraints(DockGroupId(1), DockSizeConstraints::min_size(300.0, 0.0));
    let mut d = Dock::new(tree);
    d.assert_rect("d-divider-1", [300.0, 0.0, 6.0, HEIGHT]);
    assert!(d.key("d-divider-1", "ArrowRight"));
    d.assert_rect("d-divider-1", [316.0, 0.0, 6.0, HEIGHT]);
}

#[test]
fn a_second_finger_on_another_divider_takes_nothing_from_the_first() {
    let mut d = Dock::new(split(LEFT, 0.33, group(&["a"]), split(LEFT, 0.5, group(&["b"]), group(&["e"]))));
    let finger = |d: &mut Dock, number: u32, kind, x: f32| {
        let tid = format!("d-divider-{number}");
        d.pointer_number(number, &tid, kind, x, 300.0, EventFlags::EMPTY, nativeview_abi::NV_POINTER_TYPE_TOUCH);
    };
    finger(&mut d, 1, PointerDown, 330.0);
    finger(&mut d, 1, PointerMove, 380.0);
    d.assert_ratio(0.38);
    finger(&mut d, 2, PointerDown, 660.0);
    finger(&mut d, 2, PointerMove, 700.0);
    assert_eq!(d.run(|dock| dock.split_ratio(DockSplitId(2))), Some(0.5));
    finger(&mut d, 1, PointerMove, 430.0);
    d.assert_ratio(0.43);
    finger(&mut d, 2, PointerUp, 700.0);
    assert!(d.key("d-divider-1", "Escape"));
    d.assert_ratio(0.33);
    // Once the first one is free, the other one moves.
    finger(&mut d, 1, PointerUp, 430.0);
    finger(&mut d, 2, PointerDown, 660.0);
    finger(&mut d, 2, PointerMove, 700.0);
    assert_ne!(d.run(|dock| dock.split_ratio(DockSplitId(2))), Some(0.5));
}
