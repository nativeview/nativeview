//! Swapping two panels, and taking one to a whole side of the dock: with the pointer, a finger and the keyboard.

use nativeview_abi::InteractionEvent::{PointerCancel, PointerDown, PointerMove, PointerUp};
use nativeview_abi::NV_POINTER_TYPE_TOUCH;

use super::*;

const NONE: EventFlags = EventFlags::EMPTY;
/// In group 1 of `two()`: the middle, and the place below it.
const MIDDLE: (f32, f32) = (250.0, 300.0);
const BELOW: (f32, f32) = (250.0, 420.0);

const fn tab_in(group: u32) -> DockDropTarget {
    DockDropTarget::Zone { group: DockGroupId(group), zone: DockZone::Center }
}

const fn swap_in(group: u32) -> DockDropTarget {
    DockDropTarget::Swap { group: DockGroupId(group) }
}

const fn beside(group: u32, zone: DockZone) -> DockDropTarget {
    DockDropTarget::Zone { group: DockGroupId(group), zone }
}

/// `a | (b, c) | e`: three groups in a row.
fn three() -> DockTreeState<String> {
    split(LEFT, 0.5, group(&["a"]), split(LEFT, 0.5, group(&["b", "c"]), group(&["e"])))
}

fn place_of(d: &mut Dock, panel: &str) -> (u32, usize) {
    d.run(|dock| dock.find_panel(&id(panel))).map(|(group, at)| (group.0, at)).expect("docked")
}

fn group_rect(d: &mut Dock, panel: &str) -> DockRect {
    let group = DockGroupId(d.group_of(panel));
    d.run(|dock| dock.geometry().group(group).copied()).expect("group").rect
}

/// What is saved is what comes back.
#[track_caller]
fn assert_saves(d: &mut Dock) {
    let (bytes, tree) = d.run(|dock| (dock.encode_binary().expect("encode"), dock.snapshot()));
    let back = DockTreeState::decode_binary(&bytes).expect("decode");
    assert_eq!(back, tree);
    d.run(|dock| dock.replace_layout(back));
    assert_eq!(d.run(|dock| dock.snapshot()), tree);
}

#[test]
fn below_the_middle_a_drop_swaps_the_two_panels() {
    let mut d = Dock::new(two());
    d.lift("d-tab-2-1", &[MIDDLE]);
    assert_eq!(d.aim(), Some(tab_in(1)), "the middle itself takes a tab");
    d.pointer("d-tab-2-1", PointerMove, BELOW.0, BELOW.1, NONE);
    assert_eq!(d.aim(), Some(swap_in(1)));
    let text = d.visible_text();
    assert!(text.contains("Dock as tab") && text.contains("Swap"), "both choices are seen: {text}");
    assert!(text.contains("Swap: A"), "and the chosen one is read: {text}");
    let preview = d.preview().expect("preview");
    d.pointer("d-tab-2-1", PointerUp, BELOW.0, BELOW.1, NONE);
    assert!(d.h.maybe_find("d-drop-middle").is_none());
    assert_eq!((place_of(&mut d, "c"), place_of(&mut d, "a"), place_of(&mut d, "b")), ((1, 0), (2, 1), (2, 0)));
    assert_eq!(preview, group_rect(&mut d, "c"));
    assert_eq!(d.run(|dock| dock.active_panel(DockGroupId(2))), Some(id("a")), "both can be seen");
    assert_eq!(d.take_actions(), [DockAction::Swapped { panel: id("c"), with: id("a") }]);
    assert!(d.wants_focus("d-tab-1-0"));
    d.assert_ratio_of(1, 0.5);
    assert!(d.mounts.borrow().values().all(|&mounts| mounts == 1), "nothing is mounted again");
    assert_saves(&mut d);
}

impl Dock {
    #[track_caller]
    fn assert_ratio_of(&mut self, split: u32, ratio: f32) {
        let now = self.run(|dock| dock.split_ratio(DockSplitId(split))).expect("split");
        assert!((now - ratio).abs() < 1e-3, "{now} is not {ratio}");
    }
}

#[test]
fn two_groups_of_one_panel_keep_their_places_and_sizes_in_a_swap() {
    let mut tree = split(LEFT, 0.3, DockTreeState::single(vec![panel("a").closable(false)]), group(&["b"]));
    let folds = DockSizeConstraints::NONE.with_collapse_threshold_px(90.0);
    tree.set_group_constraints(DockGroupId(1), folds);
    let mut d = Dock::new(tree);
    // `a` cannot be closed, and can be moved like any other panel.
    d.pointer("d-tab-1-0", PointerDown, 20.0, 10.0, NONE);
    d.pointer("d-tab-1-0", PointerMove, 650.0, 420.0, NONE);
    assert_eq!(d.aim(), Some(swap_in(2)));
    d.pointer("d-tab-1-0", PointerUp, 650.0, 420.0, NONE);
    assert_eq!((place_of(&mut d, "a"), place_of(&mut d, "b")), ((2, 0), (1, 0)));
    d.assert_ratio_of(1, 0.3);
    let tree = d.run(|dock| dock.snapshot());
    assert_eq!(tree.group_constraints(DockGroupId(1)), folds, "the place folds, not the panel");
    assert!(!tree.group(DockGroupId(2)).expect("group 2").panels[0].closable);
    assert!(d.h.maybe_find("d-close-2-0").is_none() && d.h.maybe_find("d-close-1-0").is_some());
}

#[test]
fn a_swap_takes_the_minimums_of_the_panels_along() {
    let wide = DockTreeState::single(vec![panel("b").min_width_px(700.0)]);
    let mut d = Dock::new(split(LEFT, 0.3, group(&["a"]), wide));
    d.pointer("d-tab-1-0", PointerDown, 20.0, 10.0, NONE);
    d.pointer("d-tab-1-0", PointerMove, 650.0, 420.0, NONE);
    let preview = d.preview().expect("preview");
    d.pointer("d-tab-1-0", PointerUp, 650.0, 420.0, NONE);
    assert_eq!(preview, group_rect(&mut d, "a"));
    assert!((group_rect(&mut d, "b").width - 700.0).abs() < 0.6);
}

fn only(center_drop: DockCenterDrop, tree: DockTreeState<String>) -> Dock {
    Dock::with(tree, Options { center_drop, ..Options::default() })
}

#[test]
fn with_tabs_alone_the_whole_middle_takes_a_tab() {
    let mut d = only(DockCenterDrop::Tab, two());
    for at in [MIDDLE, BELOW, (250.0, 20.0)] {
        d.lift("d-tab-2-1", &[at]);
        assert_eq!(d.aim(), Some(tab_in(1)), "{at:?}");
        assert!(d.h.maybe_find("d-drop-middle").is_none());
        assert!(d.visible_text().contains("Dock as tab") && !d.visible_text().contains("Swap"));
        assert!(d.key("d-tab-2-1", "Escape"));
        d.pointer("d-tab-2-1", PointerUp, at.0, at.1, NONE);
    }
    assert!(d.key("d-tab-2-1", " "));
    assert!(d.key("d-tab-2-1", "ArrowDown"));
    assert_eq!(d.aim(), Some(beside(1, DockZone::Beside(Side::Bottom))), "there is no place between");
    assert!(d.key("d-tab-2-1", "ArrowUp"));
    assert_eq!(d.aim(), Some(tab_in(1)));
}

#[test]
fn with_swaps_alone_a_header_and_a_spine_swap_as_well() {
    for at in [MIDDLE, BELOW, (250.0, 20.0)] {
        let mut d = only(DockCenterDrop::Swap, two());
        d.lift("d-tab-2-1", &[at]);
        assert_eq!(d.aim(), Some(swap_in(1)), "{at:?}");
        assert!(d.h.maybe_find("d-drop-middle").is_none());
        assert!(d.visible_text().contains("Swap") && !d.visible_text().contains("Dock as tab"));
        d.pointer("d-tab-2-1", PointerUp, at.0, at.1, NONE);
        assert_eq!((place_of(&mut d, "c"), place_of(&mut d, "a")), ((1, 0), (2, 1)));
    }
    let mut d = only(DockCenterDrop::Swap, two());
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    d.lift("d-tab-2-1", &[(30.0, 300.0)]);
    assert_eq!(d.aim(), Some(swap_in(1)));
    let preview = d.preview().expect("preview");
    d.pointer("d-tab-2-1", PointerUp, 30.0, 300.0, NONE);
    assert_eq!(preview, group_rect(&mut d, "c"), "the group opens for it");
    let swapped = DockAction::Swapped { panel: id("c"), with: id("a") };
    let opened = DockAction::Collapsed { group: DockGroupId(1), collapsed: false };
    assert_eq!(d.take_actions(), [swapped, opened]);
}

#[test]
fn with_swaps_alone_arrows_go_through_one_middle() {
    let mut d = only(DockCenterDrop::Swap, two());
    assert!(d.key("d-tab-2-1", " "));
    for (key, target) in [
        ("ArrowUp", beside(1, DockZone::Beside(Side::Top))),
        ("ArrowDown", swap_in(1)),
        ("ArrowDown", beside(1, DockZone::Beside(Side::Bottom))),
        ("ArrowUp", swap_in(1)),
        ("ArrowLeft", beside(1, DockZone::Beside(Side::Left))),
        ("Tab", swap_in(1)),
    ] {
        assert!(d.key("d-tab-2-1", key));
        assert_eq!(d.aim(), Some(target), "{key}");
    }
}

#[test]
fn with_swaps_alone_no_group_gets_another_tab() {
    let most_tabs = |d: &mut Dock| {
        let tree = d.run(|dock| dock.snapshot());
        (1..40).filter_map(|group| tree.group(DockGroupId(group)).map(|group| group.panels.len())).max().unwrap_or(0)
    };
    let row = || split(LEFT, 0.5, group(&["a"]), split(DOWN, 0.5, group(&["b"]), group(&["e"])));
    // Everywhere in the dock and around it, with one group folded and without.
    for folded in [None, Some(DockGroupId(1)), Some(DockGroupId(3))] {
        let across = [-20.0, 5.0, 30.0, 100.0, 250.0, 490.0, 520.0, 750.0, 990.0, 1020.0];
        let down = [-15.0, 4.0, 20.0, 60.0, 200.0, 310.0, 330.0, 440.0, 590.0, 615.0];
        for (x, y) in across.into_iter().flat_map(|x| down.map(|y| (x, y))) {
            let mut d = only(DockCenterDrop::Swap, row());
            if let Some(group) = folded {
                d.run(|dock| dock.collapse_group(group));
            }
            d.lift("d-tab-2-0", &[(x, y)]);
            d.pointer("d-tab-2-0", PointerUp, x, y, NONE);
            assert_eq!(most_tabs(&mut d), 1, "{x}, {y}, {folded:?}");
        }
        for keys in ["", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Tab"].map(|key| [key; 7]) {
            for count in 0..keys.len() {
                let mut d = only(DockCenterDrop::Swap, row());
                if let Some(group) = folded {
                    d.run(|dock| dock.collapse_group(group));
                }
                d.key("d-tab-2-0", " ");
                for key in keys.iter().take(count).filter(|key| !key.is_empty()) {
                    d.key("d-tab-2-0", key);
                }
                d.key("d-tab-2-0", "Enter");
                assert_eq!(most_tabs(&mut d), 1, "{count} times {}, {folded:?}", keys[0]);
            }
        }
    }
}

#[test]
fn tabs_that_a_layout_already_has_stay_until_people_take_them_away() {
    let bytes = two().encode_binary().expect("encode");
    let mut d = only(DockCenterDrop::Swap, DockTreeState::decode_binary(&bytes).expect("decode"));
    assert_eq!(d.run(|dock| dock.snapshot()), two());
    assert!(d.key("d-tab-2-0", "ArrowRight"), "they work as before");
    assert!(d.key_with("d-tab-2-1", "ArrowLeft", SHIFT));
    assert_eq!(place_of(&mut d, "c"), (2, 0));
    d.pointer("d-tab-1-0", PointerDown, 20.0, 10.0, NONE);
    d.pointer("d-tab-1-0", PointerMove, 750.0, 300.0, NONE);
    d.pointer("d-tab-1-0", PointerUp, 750.0, 300.0, NONE);
    assert_eq!((place_of(&mut d, "a"), place_of(&mut d, "c"), place_of(&mut d, "b")), ((2, 0), (1, 0), (2, 1)));
    d.lift("d-tab-2-1", &[(980.0, 300.0)]);
    assert_eq!(d.aim(), Some(beside(2, DockZone::Beside(Side::Right))));
    d.pointer("d-tab-2-1", PointerUp, 980.0, 300.0, NONE);
    assert_eq!(d.run(|dock| dock.group_count()), 3);
}

#[test]
fn a_lifted_panel_follows_a_change_of_what_the_middle_is_for() {
    for keyboard in [true, false] {
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let mut h = UiHarness::new(move || {
            let (dock, center) = (use_dock_state(two()), LocalSignal::new(DockCenterDrop::TabAndSwap));
            out.set(Some((dock, center)));
            let layout = DockLayout::builder()
                .dock(dock)
                .test_id("d")
                .center_drop(move || center.get())
                .render_panel(|panel: String| AnyView::new(Node::new().child(Text(panel))))
                .build();
            ThemeProvider::builder().children(AnyView::new(layout)).build()
        });
        let (dock, center) = slot.get().expect("dock");
        let mut batch = EventBatchBuf::new();
        batch.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT, node: h.find("d"), timestamp: TimestampUs(1), x: 0.0, y: 0.0, width: WIDTH, height: HEIGHT,
        });
        h.dispatch(&batch);
        if keyboard {
            h.keydown("d-tab-2-1", " ", false);
        } else {
            h.pointer_event("d-tab-2-1", PointerDown, 550.0, 10.0, 1, false);
            h.pointer_event("d-tab-2-1", PointerMove, MIDDLE.0, MIDDLE.1, 1, false);
        }
        for (now, target) in [
            (DockCenterDrop::TabAndSwap, tab_in(1)),
            (DockCenterDrop::Swap, swap_in(1)),
            (DockCenterDrop::Tab, tab_in(1)),
        ] {
            h.surface.runtime().run(|| center.set(now));
            h.render();
            let aim = h.surface.runtime().run(|| dock.drag_session()).expect("lifted").target;
            assert_eq!(aim, Some(target), "{now:?}, keyboard {keyboard}");
        }
    }
}

#[test]
fn a_panel_does_not_swap_with_its_own_group_nor_with_a_spine() {
    let mut d = Dock::new(two());
    d.lift("d-tab-2-1", &[(750.0, 420.0)]);
    assert_eq!((d.aim(), d.preview()), (None, None));
    assert!(d.h.maybe_find("d-drop-middle").is_none());
    d.pointer("d-tab-2-1", PointerMove, BELOW.0, BELOW.1, NONE);
    assert_eq!(d.aim(), Some(swap_in(1)));
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    d.pointer("d-tab-2-1", PointerMove, 30.0, 420.0, NONE);
    assert_eq!(d.aim(), Some(tab_in(1)), "nothing is in front of a spine");
    assert!(d.h.maybe_find("d-drop-middle").is_none());

    let mut tree = two();
    assert!(!tree.swap_panels(&id("b"), &id("c")) && !tree.swap_panels(&id("a"), &id("a")));
    assert!(!tree.swap_panels(&id("a"), &id("x")) && !tree.swap_panels(&id("x"), &id("a")));
    assert_eq!(tree, two());
}

#[test]
fn a_swap_by_the_app_shows_the_panel() {
    let mut d = Dock::new(three());
    assert!(d.run(|dock| dock.collapse_group(DockGroupId(1))));
    let before = d.run(|dock| dock.collapse_rev_signal().peek());
    assert!(d.run(|dock| dock.swap_panels(&id("c"), &id("a"))));
    assert!(!d.run(|dock| dock.is_group_collapsed(DockGroupId(1))));
    assert_ne!(d.run(|dock| dock.collapse_rev_signal().peek()), before);

    assert!(d.run(|dock| dock.toggle_maximize(DockGroupId(3))));
    assert!(d.run(|dock| dock.swap_panels(&id("c"), &id("b"))));
    assert_eq!(d.run(|dock| dock.maximized_group()), None);
    assert!(d.run(|dock| dock.toggle_maximize(DockGroupId(3))));
    assert!(d.run(|dock| dock.swap_panels(&id("c"), &id("e"))));
    assert_eq!(d.run(|dock| dock.maximized_group()), Some(DockGroupId(3)));
}

#[test]
fn at_each_edge_of_the_dock_a_panel_gets_the_whole_side() {
    let quarter = (WIDTH - 6.0) / 4.0;
    let low = (HEIGHT - 6.0) / 4.0;
    for ((x, y), edge, rect) in [
        ((5.0, 300.0), Side::Left, [0.0, 0.0, quarter, HEIGHT]),
        ((-20.0, 300.0), Side::Left, [0.0, 0.0, quarter, HEIGHT]),
        ((WIDTH - 5.0, 300.0), Side::Right, [WIDTH - quarter, 0.0, quarter, HEIGHT]),
        ((300.0, -12.0), Side::Top, [0.0, 0.0, WIDTH, low]),
        ((300.0, HEIGHT - 5.0), Side::Bottom, [0.0, HEIGHT - low, WIDTH, low]),
    ] {
        // `c` leaves another tab behind, and with `e` a group goes.
        for (tab, panel) in [("d-tab-2-1", "c"), ("d-tab-3-0", "e")] {
            let mut d = Dock::new(three());
            d.lift(tab, &[MIDDLE, (x, y)]);
            assert_eq!(d.aim(), Some(DockDropTarget::Edge(edge)));
            d.assert_rect("d-drop-preview", rect);
            d.pointer(tab, PointerUp, x, y, NONE);
            let landed = group_rect(&mut d, panel);
            let near = |a: f32, b: f32| (a - b).abs() < 0.6;
            assert!(near(landed.x, rect[0]) && near(landed.y, rect[1]), "{landed:?}");
            assert!(near(landed.width, rect[2]) && near(landed.height, rect[3]), "{landed:?}");
            assert_eq!(d.take_actions(), [DockAction::MovedToEdge { panel: id(panel), edge }]);
            let group = d.group_of(panel);
            assert!(d.wants_focus(&format!("d-tab-{group}-0")));
            assert!(d.mounts.borrow().values().all(|&mounts| mounts == 1), "nothing is mounted again");
            assert_saves(&mut d);
        }
    }
}

#[test]
fn a_reset_of_the_new_divider_brings_its_quarter_back() {
    let mut d = Dock::new(three());
    d.lift("d-tab-3-0", &[(5.0, 300.0)]);
    d.pointer("d-tab-3-0", PointerUp, 5.0, 300.0, NONE);
    let root = d.run(|dock| match dock.snapshot().root() {
        Some(DockNode::Split(split)) => split.id,
        other => panic!("{other:?}"),
    });
    let divider = format!("d-divider-{}", root.0);
    d.assert_ratio_of(root.0, 0.25);
    assert!(d.key_with(&divider, "ArrowRight", SHIFT));
    assert!(d.key(&divider, "Delete"));
    d.assert_ratio_of(root.0, 0.25);
}

#[test]
fn where_the_edge_of_the_dock_is_no_place_the_group_there_is() {
    // Without `a`, one group is left: its side is the side of the dock.
    let mut d = Dock::new(two());
    d.pointer("d-tab-1-0", PointerDown, 20.0, 10.0, NONE);
    d.pointer("d-tab-1-0", PointerMove, WIDTH - 5.0, 300.0, NONE);
    assert_eq!(d.aim(), Some(beside(2, DockZone::Beside(Side::Right))));
    d.pointer("d-tab-1-0", PointerMove, 5.0, 300.0, NONE);
    assert_eq!(d.aim(), None, "it is there already");
    d.pointer("d-tab-1-0", PointerMove, WIDTH + 30.0, 300.0, NONE);
    assert_eq!(d.aim(), None, "too far outside");

    let mut d = Dock::new(three());
    d.pointer("d-tab-1-0", PointerDown, 20.0, 10.0, NONE);
    d.pointer("d-tab-1-0", PointerMove, 5.0, 300.0, NONE);
    assert_eq!(d.aim(), None, "it has this side");
    d.pointer("d-tab-1-0", PointerMove, 5.0, HEIGHT - 3.0, NONE);
    assert_eq!(d.aim(), Some(DockDropTarget::Edge(Side::Bottom)));

    let mut alone = Dock::new(group(&["a"]));
    alone.pointer("d-tab-1-0", PointerDown, 20.0, 10.0, NONE);
    alone.pointer("d-tab-1-0", PointerMove, 5.0, 300.0, NONE);
    assert_eq!(alone.aim(), None);
}

#[test]
fn the_tree_refuses_an_edge_that_changes_nothing_or_is_too_deep() {
    let mut alone = group(&["a"]);
    assert!(!alone.move_panel_to_edge(&id("a"), Side::Left));
    assert!(!alone.move_panel_to_edge(&id("x"), Side::Left));
    assert_eq!(alone, group(&["a"]));
    let mut tree = two();
    assert!(!tree.move_panel_to_edge(&id("a"), Side::Left));
    assert_eq!(tree, two());
    assert!(tree.move_panel_to_edge(&id("a"), Side::Right));
    assert!(tree.toggle_maximize(DockGroupId(2)));
    assert!(tree.move_panel_to_edge(&id("c"), Side::Top));
    assert_eq!(tree.maximized_group(), None, "it can be seen");

    let mut deep = group(&["p0", "q"]);
    let mut last = DockGroupId(1);
    for at in 1..=MAX_DOCK_DEPTH {
        last = deep.add_panel(last, panel(&format!("p{at}")), DockZone::Beside(Side::Right)).expect("not too deep");
    }
    let before = deep.clone();
    assert!(!deep.move_panel_to_edge(&id("q"), Side::Left));
    assert_eq!(deep, before, "nothing is lost");
    // The deepest panel makes room for itself.
    assert!(deep.move_panel_to_edge(&id(&format!("p{MAX_DOCK_DEPTH}")), Side::Left));
    assert_eq!(deep.depth(), MAX_DOCK_DEPTH);
    assert!(deep.encode_binary().is_ok());
}

#[test]
fn the_minimum_of_a_panel_holds_at_the_edge_of_the_dock() {
    let wide = DockTreeState::single(vec![panel("b"), panel("c").min_width_px(400.0)]);
    let mut d = Dock::new(split(LEFT, 0.3, group(&["a"]), split(DOWN, 0.5, wide, group(&["e"]))));
    d.lift("d-tab-2-1", &[(5.0, 300.0)]);
    d.assert_rect("d-drop-preview", [0.0, 0.0, 400.0, HEIGHT]);
    d.pointer("d-tab-2-1", PointerUp, 5.0, 300.0, NONE);
    assert!((group_rect(&mut d, "c").width - 400.0).abs() < 0.6);
}

#[test]
fn from_right_to_left_the_edges_are_where_people_see_them() {
    let mut d = Dock::with(three(), Options { rtl: true, ..Options::default() });
    d.lift("d-tab-2-1", &[(5.0, 300.0)]);
    assert_eq!(d.aim(), Some(DockDropTarget::Edge(Side::Right)), "the trailing side is on the left");
    assert!(d.visible_text().contains("Dock left, full height"), "{}", d.visible_text());
    d.assert_rect("d-drop-preview", [0.0, 0.0, 250.0, HEIGHT]);
    assert!(d.key("d-tab-2-1", "Escape"));
    d.pointer("d-tab-2-1", PointerUp, 5.0, 300.0, NONE);

    assert!(d.key("d-tab-3-0", " "));
    for _ in 0..8 {
        d.key("d-tab-3-0", "ArrowRight");
    }
    assert_eq!(d.aim(), Some(DockDropTarget::Edge(Side::Left)));
    d.assert_rect("d-drop-preview", [WIDTH - 250.0, 0.0, 250.0, HEIGHT]);
    assert!(d.visible_text().contains("Dock right, full height"), "{}", d.visible_text());

    let mut d = Dock::with(two(), Options { rtl: true, ..Options::default() });
    d.lift("d-tab-2-1", &[(750.0, 420.0)]);
    assert_eq!(d.aim(), Some(swap_in(1)));
    let chosen = d.rect("d-drop-below-middle").expect("choice");
    assert!(chosen.contains(750.0, 420.0), "{chosen:?}");
}

#[test]
fn escape_and_a_lost_pointer_cancel_both() {
    for at in [BELOW, (5.0, 300.0)] {
        let mut d = Dock::new(three());
        let before = d.run(|dock| dock.snapshot());
        d.lift("d-tab-2-1", &[at]);
        assert!(d.preview().is_some());
        assert!(d.key("d-tab-2-1", "Escape"));
        d.pointer("d-tab-2-1", PointerUp, at.0, at.1, NONE);
        d.lift("d-tab-2-1", &[at]);
        d.pointer("d-tab-2-1", PointerCancel, at.0, at.1, NONE);
        assert_eq!((d.preview(), d.run(|dock| dock.snapshot())), (None, before));
        assert!(d.h.maybe_find("d-drop-middle").is_none());
        assert_eq!(d.take_actions(), []);
    }
}

#[test]
fn a_finger_swaps_and_docks_at_the_edge() {
    for (at, target) in [(BELOW, swap_in(1)), ((4.0, 300.0), DockDropTarget::Edge(Side::Left))] {
        let mut d = Dock::new(three());
        let finger = |d: &mut Dock, kind, x, y| d.pointer_of("d-tab-2-1", kind, x, y, NONE, NV_POINTER_TYPE_TOUCH);
        finger(&mut d, PointerDown, 550.0, 10.0);
        finger(&mut d, PointerMove, 548.0, 80.0);
        finger(&mut d, PointerMove, at.0, at.1);
        assert_eq!(d.aim(), Some(target));
        finger(&mut d, PointerUp, at.0, at.1);
        assert_eq!(d.take_actions().len(), 1);
    }
}

#[test]
fn arrows_go_through_the_middle_and_on_to_the_edge_of_the_dock() {
    let mut d = Dock::new(two());
    let tab = "d-tab-2-1";
    assert!(d.key(tab, " "));
    let walk = |d: &mut Dock, steps: &[(&str, DockDropTarget)]| {
        for (at, &(key, target)) in steps.iter().enumerate() {
            assert!(d.key(tab, key));
            assert_eq!(d.aim(), Some(target), "{key}, step {at}");
        }
    };
    walk(&mut d, &[
        ("ArrowDown", swap_in(1)),
        ("ArrowDown", beside(1, DockZone::Beside(Side::Bottom))),
        ("ArrowDown", DockDropTarget::Edge(Side::Bottom)),
        ("ArrowDown", DockDropTarget::Edge(Side::Bottom)),
        ("ArrowUp", beside(1, DockZone::Beside(Side::Bottom))),
        ("ArrowUp", swap_in(1)),
        ("ArrowUp", tab_in(1)),
        ("ArrowUp", beside(1, DockZone::Beside(Side::Top))),
        ("ArrowUp", DockDropTarget::Edge(Side::Top)),
        ("ArrowLeft", DockDropTarget::Edge(Side::Left)),
        ("ArrowRight", beside(1, DockZone::Beside(Side::Left))),
        ("ArrowDown", beside(1, DockZone::Beside(Side::Bottom))),
        ("ArrowLeft", beside(1, DockZone::Beside(Side::Left))),
        ("ArrowLeft", DockDropTarget::Edge(Side::Left)),
        ("Tab", tab_in(1)),
        ("ArrowDown", swap_in(1)),
        ("ArrowRight", beside(1, DockZone::Beside(Side::Right))),
    ]);
    assert!(d.key(tab, "ArrowLeft") && d.key(tab, "ArrowDown"));
    assert!(d.key(tab, "Enter"));
    assert_eq!(d.take_actions(), [DockAction::Swapped { panel: id("c"), with: id("a") }]);
    assert!(d.wants_focus("d-tab-1-0"));

    let mut d = Dock::new(three());
    assert!(d.key(tab, " "));
    for _ in 0..3 {
        assert!(d.key(tab, "ArrowDown"));
    }
    assert!(d.visible_text().contains("Dock bottom, full width"));
    assert!(d.key(tab, " "));
    assert_eq!(d.take_actions(), [DockAction::MovedToEdge { panel: id("c"), edge: Side::Bottom }]);
}

#[test]
fn a_lifted_panel_keeps_a_target_that_the_layout_still_has() {
    for (keys, lost) in [(&["ArrowDown"][..], "a"), (&["ArrowLeft", "ArrowLeft"][..], "e")] {
        let mut d = Dock::new(two());
        d.run(|dock| dock.add_panel(DockGroupId(2), panel("e"), DockZone::Beside(Side::Bottom)));
        assert!(d.key("d-tab-2-1", " "));
        for key in keys {
            assert!(d.key("d-tab-2-1", key));
        }
        let target = d.aim();
        d.resize(700.0, 500.0);
        assert_eq!(d.aim(), target);
        assert!(d.run(|dock| dock.close_panel(&id(lost))));
        let now = d.aim().expect("another place");
        assert!(now.group().is_none_or(|group| d.run(|dock| dock.active_panel(group)).is_some()), "{now:?}");
    }
}

/// The first tab lies in the corner of the dock. Its group stays in place without it, so a drop there would change
/// something.
#[test]
fn a_shaky_click_on_a_tab_at_the_edge_of_the_dock_moves_nothing() {
    for rtl in [false, true] {
        let tree = split(LEFT, 0.5, group(&["a", "x"]), split(DOWN, 0.5, group(&["b"]), group(&["e"])));
        for (x, y) in [(10.0, 16.0), (4.0, 28.0), (14.0, 16.0), (2.0, 16.0), (30.0, 3.0)] {
            for (dx, dy) in [(0.0, -5.0), (-5.0, 0.0), (5.0, 0.0), (0.0, 5.0)] {
                let on_screen = |x: f32| if rtl { WIDTH - x } else { x };
                let mut d = Dock::with(tree.clone(), Options { rtl, ..Options::default() });
                if y + dy >= d.header() {
                    continue;
                }
                let before = d.run(|dock| dock.snapshot());
                d.pointer("d-tab-1-0", PointerDown, on_screen(x), y, NONE);
                d.pointer("d-tab-1-0", PointerMove, on_screen(x + dx), y + dy, NONE);
                assert_eq!(d.aim(), None, "{x}, {y} by {dx}, {dy}, right to left: {rtl}");
                d.pointer("d-tab-1-0", PointerUp, on_screen(x + dx), y + dy, NONE);
                assert!(d.run(|dock| dock.snapshot()) == before && d.take_actions().is_empty());
            }
        }
    }
}

#[test]
fn a_swap_names_the_panel_that_is_in_front_now() {
    let mut d = Dock::new(two());
    d.lift("d-tab-1-0", &[(750.0, 420.0)]);
    assert!(d.visible_text().contains("Swap: B"), "{}", d.visible_text());
    assert!(d.run(|dock| dock.select_tab(DockGroupId(2), 1)));
    assert!(d.visible_text().contains("Swap: C"), "{}", d.visible_text());
    d.pointer("d-tab-1-0", PointerUp, 750.0, 420.0, NONE);
    assert_eq!(d.take_actions(), [DockAction::Swapped { panel: id("a"), with: id("c") }]);
}
