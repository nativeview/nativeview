//! A pointer between the items of a container, and beside them.

use nativeview_primitives::dnd::{
    CollisionDetector, CollisionHit, CollisionTarget, DndAxis, DndContainerId, DndItemId, DndPoint, DndRect,
    DropPosition, DropZoneConfig, detect_collision,
};

use DropPosition::{After, Before, On};

const HOME: DndContainerId = DndContainerId::of("home");
const OTHER: DndContainerId = DndContainerId::of("other");

fn item(index: usize) -> DndItemId {
    DndItemId::of(&index.to_string())
}

/// A container of this size with items of 60 by 40 pixels at these places.
fn container(axis: DndAxis, rtl: bool, size: (f32, f32), at: &[(f32, f32)]) -> Vec<CollisionTarget> {
    let target = |item, index, rect, order| CollisionTarget {
        container: HOME,
        item,
        index,
        rect,
        seen: rect,
        axis,
        rtl,
        zone: DropZoneConfig::SORTABLE,
        order,
    };
    let all = target(None, 0, DndRect::new(0.0, 0.0, size.0, size.1), 0);
    let items = at.iter().zip(0..).map(|(&(x, y), index)| {
        target(Some(item(index)), index, DndRect::new(x, y, 60.0, 40.0), index as u32 + 1)
    });
    [all].into_iter().chain(items).collect()
}

fn hit(targets: &[CollisionTarget], x: f32, y: f32) -> CollisionHit {
    let hand = DndRect::new(x - 5.0, y - 5.0, 60.0, 40.0);
    let detector = CollisionDetector::PointerWithinThenClosestCenter;
    detect_collision(detector, DndPoint::new(x, y), hand, targets).expect("the pointer is in the container")
}

fn place(targets: &[CollisionTarget], x: f32, y: f32) -> (Option<DndItemId>, DropPosition) {
    let hit = hit(targets, x, y);
    assert_eq!(hit.container, HOME);
    (hit.item, hit.position)
}

#[test]
fn a_gap_in_a_list_belongs_to_the_closer_item() {
    // The gaps are from 60 to 70, and from 110 to 120.
    let column = container(DndAxis::Vertical, false, (80.0, 300.0), &[(10.0, 20.0), (10.0, 70.0), (10.0, 120.0)]);
    let row = container(DndAxis::Horizontal, false, (400.0, 60.0), &[(20.0, 10.0), (90.0, 10.0), (160.0, 10.0)]);
    for (y, expected) in [(64.0, (0, After)), (66.0, (1, Before)), (114.0, (1, After)), (116.0, (2, Before))] {
        assert_eq!(place(&column, 40.0, y), (Some(item(expected.0)), expected.1), "{y}");
        // Also beside the items, where the container has a border.
        assert_eq!(place(&column, 2.0, y), (Some(item(expected.0)), expected.1), "{y}");
    }
    // Those of the row are from 80 to 90, and from 150 to 160.
    for (x, expected) in [(84.0, (0, After)), (86.0, (1, Before)), (154.0, (1, After)), (156.0, (2, Before))] {
        assert_eq!(place(&row, x, 30.0), (Some(item(expected.0)), expected.1), "{x}");
    }
    // Where text runs from right to left, the first one is at the right.
    let row = container(DndAxis::Horizontal, true, (400.0, 60.0), &[(160.0, 10.0), (90.0, 10.0), (20.0, 10.0)]);
    for (x, expected) in [(156.0, (0, After)), (154.0, (1, Before)), (86.0, (1, After)), (84.0, (2, Before))] {
        assert_eq!(place(&row, x, 30.0), (Some(item(expected.0)), expected.1), "{x}");
    }
}

/// There, an item goes to the end of a list, whatever the last one is in.
#[test]
fn in_front_of_a_list_and_behind_it_is_the_container() {
    let column = container(DndAxis::Vertical, false, (80.0, 300.0), &[(10.0, 20.0), (10.0, 70.0)]);
    for y in [5.0, 115.0, 295.0] {
        assert_eq!(place(&column, 40.0, y), (None, On), "{y}");
    }
    let row = container(DndAxis::Horizontal, false, (400.0, 60.0), &[(20.0, 10.0), (90.0, 10.0)]);
    for x in [5.0, 155.0, 390.0] {
        assert_eq!(place(&row, x, 30.0), (None, On), "{x}");
    }
    let empty = container(DndAxis::Grid, false, (80.0, 300.0), &[]);
    assert_eq!(place(&empty, 40.0, 100.0), (None, On));
}

/// Three columns and two rows. The last place is free.
#[test]
fn everything_in_a_grid_belongs_to_an_item() {
    let at = [(10.0, 10.0), (80.0, 10.0), (150.0, 10.0), (10.0, 60.0), (80.0, 60.0)];
    let grid = container(DndAxis::Grid, false, (220.0, 300.0), &at);
    for (x, y, expected) in [
        // Between two of them, and beside the first and the last of a row.
        (74.0, 30.0, (0, After)),
        (76.0, 30.0, (1, Before)),
        (5.0, 30.0, (0, Before)),
        (215.0, 30.0, (2, After)),
        // The gap below a row belongs to the row, and what is above the first one to that.
        (20.0, 59.0, (0, Before)),
        (100.0, 2.0, (1, Before)),
        // The free place, and everything below.
        (180.0, 80.0, (4, After)),
        (180.0, 290.0, (4, After)),
        (20.0, 290.0, (3, Before)),
    ] {
        assert_eq!(place(&grid, x, y), (Some(item(expected.0)), expected.1), "{x} {y}");
    }
    // One that is lower than the others in its row has the room below it.
    let mut uneven = container(DndAxis::Grid, false, (220.0, 300.0), &at);
    uneven[2].rect.height = 10.0;
    uneven[2].seen.height = 10.0;
    assert_eq!(place(&uneven, 82.0, 45.0), (Some(item(1)), Before));
    let mirrored = container(DndAxis::Grid, true, (220.0, 300.0), &at.map(|(x, y)| (160.0 - x, y)));
    assert_eq!(place(&mirrored, 40.0, 290.0), (Some(item(4)), After));
}

#[test]
fn a_gap_does_not_belong_to_what_is_elsewhere_or_scrolled_away() {
    let mut column = container(DndAxis::Vertical, false, (80.0, 300.0), &[(10.0, 20.0), (10.0, 70.0), (10.0, 120.0)]);
    // This one is closer, but in another container that ends in front of the pointer.
    let rect = DndRect::new(80.5, 60.0, 60.0, 10.0);
    column.push(CollisionTarget { container: OTHER, item: Some(item(9)), rect, seen: rect, ..column[1] });
    assert_eq!(place(&column, 79.0, 64.0), (Some(item(0)), After));
    // The first one is behind a heading now, so nothing is above the gap that people could mean.
    column[1].seen = DndRect::ZERO;
    assert_eq!(place(&column, 40.0, 64.0), (None, On));
}
