//! Where groups, panels and dividers are: pixel minimums, spines, and what is under a point.

use super::*;

fn viewport() -> DockViewport {
    DockViewport { width: WIDTH, height: HEIGHT, divider: 6.0, header: 32.0, spine: SPINE }
}

fn solve(tree: &DockTreeState<String>) -> DockLayoutGeometry {
    DockLayoutGeometry::of(tree, viewport())
}

#[track_caller]
fn assert_at(geometry: &DockLayoutGeometry, group: u32, [x, y, width, height]: [f32; 4]) {
    let rect = geometry.group(DockGroupId(group)).expect("group").rect;
    let near = |a: f32, b: f32| (a - b).abs() < 0.6;
    assert!(
        near(rect.x, x) && near(rect.y, y) && near(rect.width, width) && near(rect.height, height),
        "group {group} is at {rect:?} and not at {:?}",
        [x, y, width, height],
    );
}

fn collapsed(mut tree: DockTreeState<String>, groups: &[u32]) -> DockTreeState<String> {
    for &group in groups {
        assert!(tree.collapse_group(DockGroupId(group)));
    }
    tree
}

#[test]
fn pixel_minimums_of_panels_and_groups_hold_and_a_tight_dock_shares_what_there_is() {
    let min = |id: &str, px| DockTreeState::single(vec![panel(id).min_width_px(px)]);
    let mut tree = split(LEFT, 0.15, min("a", 300.0), min("b", 400.0));
    assert_at(&solve(&tree), 1, [0.0, 0.0, 300.0, HEIGHT]);
    assert_at(&solve(&tree), 2, [306.0, 0.0, 700.0, HEIGHT]);
    tree.set_split_ratio(DockSplitId(1), 0.9);
    assert_at(&solve(&tree), 1, [0.0, 0.0, 600.0, HEIGHT]);
    tree.set_group_constraints(DockGroupId(2), DockSizeConstraints::min_size(500.0, 0.0));
    assert_at(&solve(&tree), 1, [0.0, 0.0, 500.0, HEIGHT]);

    let tight = DockLayoutGeometry::of(&tree, DockViewport { width: 406.0, ..viewport() });
    assert_at(&tight, 1, [0.0, 0.0, 150.0, HEIGHT]);
    assert_at(&tight, 2, [156.0, 0.0, 250.0, HEIGHT]);

    // A tab that is not in front counts too: no divider moves when people switch tabs.
    let mut tabs = split(LEFT, 0.1, DockTreeState::single(vec![panel("a"), panel("b").min_width_px(250.0)]), group(&["c"]));
    assert_at(&solve(&tabs), 1, [0.0, 0.0, 250.0, HEIGHT]);
    assert!(tabs.select_tab(DockGroupId(1), 1));
    assert_at(&solve(&tabs), 1, [0.0, 0.0, 250.0, HEIGHT]);
}

#[test]
fn a_side_that_is_split_itself_has_a_tenth_and_the_minimums_of_all_its_groups() {
    let nested = split(LEFT, 0.5, split(LEFT, 0.5, group(&["a"]), group(&["b"])), group(&["c"]));
    let geometry = solve(&nested);
    let split_1 = geometry.split(DockSplitId(1)).expect("split 1");
    assert!((split_1.min_ratio - 0.1).abs() < 1e-3, "{}", split_1.min_ratio);
    assert!((split_1.max_ratio - 0.9).abs() < 1e-3, "{}", split_1.max_ratio);

    let mut nested = nested;
    for group in [1, 2] {
        nested.set_group_constraints(DockGroupId(group), DockSizeConstraints::min_size(200.0, 0.0));
    }
    let min = solve(&nested).split(DockSplitId(1)).expect("split 1").min_ratio;
    assert!((min - 0.406).abs() < 1e-3, "two minimums and the divider: {min}");
}

#[test]
fn a_folded_side_is_as_thick_as_its_spines_and_the_ratio_comes_back() {
    let mut tree = collapsed(split(LEFT, 0.42, group(&["a"]), group(&["b"])), &[1]);
    assert_at(&solve(&tree), 1, [0.0, 0.0, SPINE, HEIGHT]);
    assert_at(&solve(&tree), 2, [SPINE + 6.0, 0.0, WIDTH - SPINE - 6.0, HEIGHT]);
    assert!(tree.uncollapse_group(DockGroupId(1)));
    assert!(!tree.uncollapse_group(DockGroupId(1)));
    assert_at(&solve(&tree), 1, [0.0, 0.0, 420.0, HEIGHT]);

    // Two spines one beside the other, and their divider.
    let row = split(LEFT, 0.5, split(LEFT, 0.7, group(&["a"]), group(&["b"])), group(&["c"]));
    let geometry = solve(&collapsed(row, &[1, 2]));
    assert_at(&geometry, 1, [0.0, 0.0, SPINE, HEIGHT]);
    assert_at(&geometry, 2, [SPINE + 6.0, 0.0, SPINE, HEIGHT]);
    assert_at(&geometry, 3, [2.0 * SPINE + 12.0, 0.0, WIDTH - 2.0 * SPINE - 12.0, HEIGHT]);
}

#[test]
fn spines_do_not_grow_when_both_sides_are_folded() {
    let row = solve(&collapsed(split(LEFT, 0.5, group(&["a"]), group(&["b"])), &[1, 2]));
    assert_at(&row, 1, [0.0, 0.0, SPINE, HEIGHT]);
    assert_at(&row, 2, [SPINE + 6.0, 0.0, SPINE, HEIGHT]);
    let column = solve(&collapsed(split(DOWN, 0.5, group(&["a"]), group(&["b"])), &[1, 2]));
    assert_at(&column, 1, [0.0, 0.0, WIDTH, SPINE]);
    assert_at(&column, 2, [0.0, SPINE + 6.0, WIDTH, SPINE]);
    let alone = solve(&collapsed(group(&["a"]), &[1]));
    assert_at(&alone, 1, [0.0, 0.0, SPINE, HEIGHT]);
}

#[test]
fn a_spine_lies_along_the_side_it_was_folded_from() {
    let spine = |geometry: &DockLayoutGeometry, group| geometry.group(DockGroupId(group)).expect("group").spine;
    let column = solve(&collapsed(split(DOWN, 0.5, group(&["a"]), group(&["b"])), &[1]));
    assert_at(&column, 1, [0.0, 0.0, WIDTH, SPINE]);
    assert_eq!(spine(&column, 1), Some(DOWN));
    assert_eq!(spine(&column, 2), None);

    // A column folded as a whole is one spine wide. Its groups share the height, and there is nothing to resize.
    let tree = split(LEFT, 0.5, split(DOWN, 0.25, group(&["a"]), group(&["b"])), group(&["c"]));
    let geometry = solve(&collapsed(tree, &[1, 2]));
    assert_at(&geometry, 1, [0.0, 0.0, SPINE, 150.0]);
    assert_at(&geometry, 2, [0.0, 156.0, SPINE, 450.0]);
    assert_at(&geometry, 3, [SPINE + 6.0, 0.0, WIDTH - SPINE - 6.0, HEIGHT]);
    assert_eq!((spine(&geometry, 1), spine(&geometry, 2)), (Some(LEFT), Some(LEFT)));
    assert!(!geometry.split(DockSplitId(2)).expect("inner").resizable);
    assert!(geometry.split(DockSplitId(1)).expect("outer").resizable);
}

#[test]
fn a_maximized_group_has_all_of_the_dock_and_folding_ends_it() {
    let mut tree = two();
    assert!(tree.toggle_maximize(DockGroupId(2)));
    let geometry = solve(&tree);
    assert_at(&geometry, 2, [0.0, 0.0, WIDTH, HEIGHT]);
    assert!(!geometry.group(DockGroupId(1)).expect("group 1").visible);
    assert!(!geometry.split(DockSplitId(1)).expect("split").visible);
    assert_eq!(geometry.hit_test(10.0, 300.0).map(|(group, _)| group), Some(DockGroupId(2)));
    assert!(tree.collapse_group(DockGroupId(2)));
    assert_eq!(tree.maximized_group(), None);
}

#[test]
fn a_header_or_a_spine_takes_a_tab_and_the_edges_of_a_panel_split_it() {
    let geometry = solve(&collapsed(two(), &[1]));
    let right = |x, y| geometry.hit_test(x, y);
    assert_eq!(right(20.0, 5.0), Some((DockGroupId(1), DockZone::Center)));
    assert_eq!(right(500.0, 4.0), Some((DockGroupId(2), DockZone::Center)), "header");
    assert_eq!(right(500.0, 40.0), Some((DockGroupId(2), DockZone::Beside(Side::Top))));
    assert_eq!(right(500.0, 600.0), Some((DockGroupId(2), DockZone::Beside(Side::Bottom))));
    assert_eq!(right(60.0, 300.0), Some((DockGroupId(2), DockZone::Beside(Side::Left))));
    assert_eq!(right(1000.0, 300.0), Some((DockGroupId(2), DockZone::Beside(Side::Right))));
    assert_eq!(right(500.0, 300.0), Some((DockGroupId(2), DockZone::Center)));
    assert_eq!(right(47.0, 300.0), None, "divider");
    for outside in [(-1.0, 5.0), (5.0, 700.0), (f32::NAN, 5.0), (5.0, f32::INFINITY)] {
        assert_eq!(right(outside.0, outside.1), None);
    }
}

#[test]
fn the_edge_of_the_dock_reaches_in_and_out_but_not_over_a_header() {
    let geometry = solve(&two());
    let at = |x, y| geometry.edge_at(x, y);
    for (x, y, edge) in [
        (15.0, 300.0, Side::Left),
        (-24.0, 300.0, Side::Left),
        (WIDTH - 15.0, 300.0, Side::Right),
        (WIDTH + 24.0, 300.0, Side::Right),
        (500.0, -8.5, Side::Top),
        (-8.5, 16.0, Side::Left),
        (WIDTH + 8.5, 16.0, Side::Right),
        (500.0, -24.0, Side::Top),
        (500.0, HEIGHT - 15.0, Side::Bottom),
        (500.0, HEIGHT + 24.0, Side::Bottom),
        // In a corner, the nearer one.
        (3.0, HEIGHT - 9.0, Side::Left),
        (9.0, HEIGHT - 3.0, Side::Bottom),
    ] {
        assert_eq!(at(x, y), Some(edge), "{x}, {y}");
    }
    for (x, y) in [
        (16.0, 300.0), (500.0, 0.0), (500.0, -8.0), (1.0, 16.0), (-8.0, 16.0), (WIDTH - 1.0, 16.0), (WIDTH + 8.0, 16.0), (500.0, 300.0), (-25.0, 300.0), (500.0, HEIGHT + 25.0), (-5.0, -30.0),
        (f32::NAN, 300.0), (500.0, f32::INFINITY),
    ] {
        assert_eq!(at(x, y), None, "{x}, {y}");
    }
    let bare = DockLayoutGeometry::of(&two(), DockViewport { header: 0.0, ..viewport() });
    assert_eq!(bare.edge_at(500.0, 15.0), Some(Side::Top));
    let folded = solve(&collapsed(two(), &[1]));
    assert_eq!(folded.edge_at(5.0, 16.0), Some(Side::Left), "a spine has no header");
    let small = DockLayoutGeometry::of(&two(), DockViewport { width: 80.0, height: 80.0, ..viewport() });
    assert_eq!(small.edge_at(11.0, 40.0), None, "the edge leaves space for the groups");
}

#[test]
fn the_two_places_in_the_middle_fill_it() {
    for height in [60.0, 150.0, 606.0] {
        let geometry = DockLayoutGeometry::of(&two(), DockViewport { height, ..viewport() });
        let group = geometry.group(DockGroupId(1)).expect("group 1");
        let [middle, other] = group.center_rects();
        assert!((middle.y + middle.height - other.y).abs() < 1e-3);
        assert!((other.y + other.height - group.body_rect.y - group.body_rect.height * 0.75).abs() < 1e-3);
        assert!(middle.height >= other.height - 1e-3, "{height}");
        for rect in [middle, other] {
            let hit = geometry.hit_test(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
            assert_eq!(hit, Some((DockGroupId(1), DockZone::Center)), "{height}");
        }
    }
}

#[test]
fn sizes_that_are_no_sizes_do_no_harm() {
    let tree = collapsed(two(), &[1]);
    for size in [0.0, -5.0, f32::NAN, f32::INFINITY, 3.0, 20.0] {
        let viewport = DockViewport { width: size, height: size, divider: size, header: size, spine: size };
        let geometry = DockLayoutGeometry::of(&tree, viewport);
        for group in &geometry.groups {
            let DockRect { x, y, width, height } = group.rect;
            assert!([x, y, width, height].iter().all(|v| v.is_finite() && *v >= 0.0), "{size}: {:?}", group.rect);
            assert!(group.body_rect.height >= 0.0);
            assert!(group.center_rects().iter().all(|rect| rect.height >= 0.0 && rect.width >= 0.0));
        }
    }
}
