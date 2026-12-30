//! Where people see what they drag, and what they drag it over, when something around it is scrolled.

use nativeview_abi::{NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH};
use nativeview_primitives::dnd::{
    AutoScrollConfig, CollisionDetector, ContainerDescriptor, DndContainerId, DndEvent, DndItemId, DndPoint, DndRect,
    DragDropConfig, DragDropEngine, DropPosition, ItemDescriptor, ScrollContainerState, compute_auto_scroll_velocity,
};

/// The heading of a lane.
const HEADING: f32 = 40.0;

const PAGE: DndContainerId = DndContainerId::of("page");
const LEFT: DndContainerId = DndContainerId::of("left");
const RIGHT: DndContainerId = DndContainerId::of("right");

fn card(lane: &str, at: usize) -> DndItemId {
    DndItemId::of(&format!("{lane}-{at}"))
}

const fn at(x: f32, y: f32) -> DndPoint {
    DndPoint::new(x, y)
}

/// Two lanes of 200 by 400 in a page that scrolls sideways. Each has 20 cards of 100 below its heading.
fn board() -> DragDropEngine {
    let mut engine = DragDropEngine::new(DragDropConfig::default());
    let page = ScrollContainerState { allow_x: true, ..ScrollContainerState::new(PAGE) };
    let page = ContainerDescriptor { disabled: true, scroll: Some(page), ..ContainerDescriptor::new(PAGE, "") };
    engine.register_container(page);
    engine.update_container_rect(PAGE, DndRect::new(0.0, 0.0, 400.0, 400.0));
    for (id, name, x) in [(LEFT, "left", 0.0), (RIGHT, "right", 200.0)] {
        let scroll = ScrollContainerState { allow_y: true, header: HEADING, nesting_depth: 1, ..ScrollContainerState::new(id) };
        let lane = ContainerDescriptor { parent_container: Some(PAGE), scroll: Some(scroll), ..ContainerDescriptor::new(id, name) };
        engine.register_container(lane);
        engine.update_container_rect(id, DndRect::new(x, 0.0, 200.0, 400.0));
        for index in 0..20 {
            engine.register_item(ItemDescriptor::new(card(name, index), id, index, format!("{name} {index}")));
            engine.update_item_rect(card(name, index), DndRect::new(x, HEADING + 100.0 * index as f32, 200.0, 100.0));
        }
    }
    engine
}

fn rect_of(engine: &DragDropEngine, id: DndItemId) -> DndRect {
    engine.item_rect(id).expect("a card")
}

fn press(engine: &mut DragDropEngine, id: DndItemId, point: DndPoint, ms: u64) {
    assert_eq!(engine.pointer_down(id, 1, NV_POINTER_TYPE_MOUSE, point, ms), None);
}

fn drag(engine: &mut DragDropEngine, point: DndPoint, ms: u64) {
    engine.pointer_move(1, point, ms);
    assert!(engine.is_dragging());
}

fn hand(engine: &DragDropEngine) -> DndRect {
    engine.overlay_pose().rect
}

/// Which card people would drop something on.
fn over(engine: &DragDropEngine) -> Option<DndItemId> {
    engine.active_target().and_then(|hit| hit.item)
}

#[test]
fn it_does_not_matter_whether_the_layout_or_the_scroller_speaks_first() {
    let laid_out = DndRect::new(0.0, 1_040.0, 200.0, 100.0);
    let mut first = board();
    first.update_container_scroll(LEFT, 0.0, 900.0, 0.0, 2_040.0);
    first.update_container_scroll(PAGE, 50.0, 0.0, 800.0, 0.0);
    first.update_item_rect(card("left", 10), laid_out);
    let mut last = board();
    last.update_item_rect(card("left", 10), laid_out);
    last.update_container_scroll(PAGE, 50.0, 0.0, 800.0, 0.0);
    last.update_container_scroll(LEFT, 0.0, 900.0, 0.0, 2_040.0);
    let seen = DndRect::new(-50.0, 140.0, 200.0, 100.0);
    assert_eq!((rect_of(&first, card("left", 10)), rect_of(&last, card("left", 10))), (seen, seen));
    // A list that only mounts what people see lays the same card out again and again.
    for _ in 0..3 {
        first.update_item_rect(card("left", 10), laid_out);
    }
    assert_eq!(rect_of(&first, card("left", 10)), seen);
}

#[test]
fn an_item_that_comes_later_is_where_people_see_it() {
    let mut engine = board();
    engine.update_container_scroll(LEFT, 0.0, 1_000.0, 0.0, 5_000.0);
    let rect = DndRect::new(0.0, 1_100.0, 200.0, 100.0);
    engine.register_item(ItemDescriptor { rect, ..ItemDescriptor::new(card("left", 30), LEFT, 30, "New") });
    assert_eq!(rect_of(&engine, card("left", 30)), DndRect::new(0.0, 100.0, 200.0, 100.0));
    // When something else about it changes, it stays there.
    engine.register_item(ItemDescriptor::new(card("left", 30), LEFT, 31, "Renamed"));
    assert_eq!(rect_of(&engine, card("left", 30)), DndRect::new(0.0, 100.0, 200.0, 100.0));
    // In another lane, nobody knows yet where it is.
    engine.register_item(ItemDescriptor::new(card("left", 30), RIGHT, 0, "Moved"));
    assert!(!rect_of(&engine, card("left", 30)).is_valid());
}

#[test]
fn a_card_goes_to_the_hand_from_where_people_see_it() {
    // The layout has the card at 240, and people see it at 140.
    for knows_before_the_drag in [true, false] {
        let mut engine = board();
        press(&mut engine, card("left", 2), at(20.0, 150.0), 100);
        if knows_before_the_drag {
            engine.set_outer_scroll(Some(at(0.0, 100.0)), 101);
            drag(&mut engine, at(30.0, 170.0), 116);
        } else {
            // A fast hand: hosts only say how far a page is scrolled when somebody asks.
            drag(&mut engine, at(30.0, 170.0), 116);
            engine.set_outer_scroll(Some(at(0.0, 100.0)), 117);
        }
        assert_eq!(hand(&engine), DndRect::new(10.0, 160.0, 200.0, 100.0), "{knows_before_the_drag}");
        // Under the pointer is the place of the card in the hand. Behind the one above is where it was.
        assert_eq!(over(&engine), Some(card("left", 1)));
        assert_eq!(engine.active_target().map(|hit| hit.position), Some(DropPosition::After));
        drag(&mut engine, at(250.0, 190.0), 132);
        assert_eq!(over(&engine), Some(card("right", 2)));
    }
}

#[test]
fn a_finger_that_holds_a_card_takes_it_from_where_people_see_it() {
    let mut engine = board();
    let id = card("left", 2);
    assert_eq!(engine.pointer_down(id, 7, NV_POINTER_TYPE_TOUCH, at(20.0, 150.0), 100), None);
    engine.set_outer_scroll(Some(at(0.0, 100.0)), 101);
    assert!(engine.force_activate_touch_gesture(id, at(20.0, 150.0), 600).is_some());
    assert_eq!(hand(&engine), DndRect::new(0.0, 140.0, 200.0, 100.0));
}

#[test]
fn a_page_that_scrolls_during_a_drag_moves_everything_but_the_hand() {
    let mut engine = board();
    engine.set_outer_scroll(Some(at(0.0, 0.0)), 90);
    press(&mut engine, card("left", 0), at(20.0, 60.0), 100);
    drag(&mut engine, at(250.0, 200.0), 116);
    assert_eq!(over(&engine), Some(card("right", 1)));
    let before = hand(&engine);
    let event = engine.set_outer_scroll(Some(at(0.0, 100.0)), 132);
    assert!(matches!(event, Some(DndEvent::DragOver { hit: Some(hit), .. }) if hit.item == Some(card("right", 2))));
    assert_eq!(hand(&engine), before);
    // It goes back to where its place is now.
    assert!(engine.cancel(150).is_some());
    let home = land(&mut engine, 166);
    assert!((home.x.abs() < 2.0) && (home.y - (HEADING - 100.0)).abs() < 2.0, "{home:?}");
}

/// People let go of a card, and the page goes on scrolling while it flies.
#[test]
fn a_card_flies_to_where_its_place_is_and_not_to_where_it_was() {
    let mut engine = board();
    engine.set_outer_scroll(Some(at(0.0, 0.0)), 90);
    press(&mut engine, card("left", 0), at(20.0, 60.0), 100);
    drag(&mut engine, at(150.0, 300.0), 116);
    assert!(engine.cancel(132).is_some());
    for ms in [148, 164] {
        engine.tick(ms, &mut []);
    }
    engine.set_outer_scroll(Some(at(0.0, 30.0)), 170);
    let home = land(&mut engine, 180);
    assert!((home.x.abs() < 2.0) && (home.y - (HEADING - 30.0)).abs() < 2.0, "{home:?}");
}

/// The last place where people see a card that they let go of.
fn land(engine: &mut DragDropEngine, from_ms: u64) -> DndRect {
    let mut last = hand(engine);
    let mut frames = (from_ms..from_ms + 5_000).step_by(16);
    let has_landed = frames.any(|ms| {
        let is_down = engine.tick(ms, &mut []).drop_settled;
        if !is_down {
            last = hand(engine);
        }
        is_down
    });
    assert!(has_landed, "it still flies: {last:?}");
    last
}

#[test]
fn nobody_has_to_know_after_the_drag() {
    let mut engine = board();
    let before = rect_of(&engine, card("left", 2));
    engine.set_outer_scroll(Some(at(10.0, 100.0)), 90);
    assert_eq!(rect_of(&engine, card("left", 2)), before.translated(-10.0, -100.0));
    assert_eq!(engine.set_outer_scroll(None, 100), None);
    assert_eq!(rect_of(&engine, card("left", 2)), before);
    engine.set_outer_scroll(Some(at(f32::NAN, 0.0)), 110);
    assert_eq!(rect_of(&engine, card("left", 2)), before, "a broken number is none");
}

#[test]
fn an_item_that_was_never_laid_out_is_held_where_people_press_it() {
    let mut engine = board();
    engine.register_item(ItemDescriptor::new(DndItemId::of("new"), LEFT, 40, "New"));
    press(&mut engine, DndItemId::of("new"), at(20.0, 150.0), 100);
    drag(&mut engine, at(40.0, 150.0), 116);
    engine.set_outer_scroll(Some(at(0.0, 100.0)), 117);
    assert_eq!((hand(&engine).x, hand(&engine).y), (40.0, 150.0));
}

#[test]
fn what_is_scrolled_away_cannot_be_hit() {
    let detectors = [
        CollisionDetector::PointerWithin,
        CollisionDetector::ClosestCenter,
        CollisionDetector::ClosestCorners,
        CollisionDetector::RectIntersection,
        CollisionDetector::PointerWithinThenClosestCenter,
    ];
    for detector in detectors {
        let mut engine = board();
        engine.set_detector(detector);
        engine.update_container_scroll(RIGHT, 0.0, 250.0, 0.0, 2_040.0);
        press(&mut engine, card("left", 0), at(20.0, 60.0), 100);
        // Behind the heading is the end of the second card, and everything above it is farther up.
        let mut seen = Vec::new();
        for (step, y) in (-100..500).step_by(10).enumerate() {
            drag(&mut engine, at(300.0, y as f32), 116 + 16 * step as u64);
            seen.extend(over(&engine));
        }
        seen.dedup();
        let shown = [2, 3, 4, 5, 6].map(|index| card("right", index));
        assert!(seen.iter().all(|id| shown.contains(id) || (0..20).any(|index| *id == card("left", index))), "{detector:?}");
        assert!(!seen.contains(&card("right", 0)) && !seen.contains(&card("right", 1)), "{detector:?}");
        assert!(!seen.contains(&card("right", 7)), "{detector:?}");
    }
}

#[test]
fn a_heading_belongs_to_the_lane_and_not_to_the_card_behind_it() {
    let mut engine = board();
    engine.update_container_scroll(RIGHT, 0.0, 250.0, 0.0, 2_040.0);
    press(&mut engine, card("left", 0), at(20.0, 60.0), 100);
    drag(&mut engine, at(300.0, HEADING - 5.0), 116);
    let hit = engine.active_target().expect("a lane");
    assert_eq!((hit.container, hit.item), (RIGHT, None));
    drag(&mut engine, at(300.0, HEADING + 5.0), 132);
    assert_eq!(over(&engine), Some(card("right", 2)));
}

/// The right lane is half out of the page. What is there cannot be hit, although the lane shows it.
#[test]
fn a_lane_that_is_scrolled_out_of_the_page_is_no_target() {
    let mut engine = board();
    engine.update_container_rect(PAGE, DndRect::new(0.0, 0.0, 300.0, 400.0));
    engine.update_container_scroll(PAGE, 0.0, 0.0, 400.0, 0.0);
    engine.set_detector(CollisionDetector::PointerWithin);
    press(&mut engine, card("left", 0), at(20.0, 60.0), 100);
    drag(&mut engine, at(290.0, 200.0), 116);
    assert_eq!(over(&engine), Some(card("right", 1)));
    drag(&mut engine, at(310.0, 200.0), 132);
    assert_eq!(engine.active_target(), None);
}

/// People hold a card over one that opens after a moment. When it scrolls behind the heading, it does not open.
#[test]
fn something_that_scrolls_behind_the_heading_does_not_open() {
    let mut engine = board();
    let folder = ItemDescriptor { collapsible: true, ..ItemDescriptor::new(card("right", 0), RIGHT, 0, "Folder") };
    engine.register_item(folder);
    press(&mut engine, card("left", 0), at(20.0, 60.0), 100);
    drag(&mut engine, at(300.0, HEADING + 5.0), 116);
    assert_eq!(over(&engine), Some(card("right", 0)));
    engine.update_container_scroll(RIGHT, 0.0, 100.0, 0.0, 2_040.0);
    let opened = (132..3_000).step_by(16).filter_map(|ms| engine.tick(ms, &mut []).hover_expand).count();
    assert_eq!(opened, 0);
}

#[test]
fn the_keys_hold_a_card_where_people_see_its_place() {
    let mut engine = board();
    engine.set_outer_scroll(Some(at(0.0, 100.0)), 90);
    assert!(engine.handle_key(card("left", 2), " ", 100).is_some());
    assert_eq!(hand(&engine), DndRect::new(0.0, 140.0, 200.0, 100.0));
    // Before it goes anywhere, and after.
    engine.set_outer_scroll(Some(at(0.0, 120.0)), 110);
    assert_eq!(hand(&engine), DndRect::new(0.0, 120.0, 200.0, 100.0));
    assert!(engine.handle_key(card("left", 2), "ArrowDown", 120).is_some());
    let seen = hand(&engine).y;
    engine.update_container_scroll(LEFT, 0.0, 30.0, 0.0, 2_040.0);
    assert_eq!(hand(&engine).y, seen - 30.0);
}

/// Over the heading, a lane goes back to its start as fast as at the edge below it.
#[test]
fn a_heading_scrolls_the_lane_below_it() {
    let lane = ScrollContainerState {
        viewport_rect: DndRect::new(0.0, 0.0, 200.0, 400.0),
        scroll_y: 500.0,
        content_height: 2_000.0,
        allow_y: true,
        header: HEADING,
        ..ScrollContainerState::new(LEFT)
    };
    let speed = |y| compute_auto_scroll_velocity(at(100.0, y), &lane, AutoScrollConfig::default()).1;
    assert!(speed(HEADING) < 0.0 && speed(HEADING - 20.0) == speed(HEADING));
    assert!(speed(HEADING + 30.0) > speed(HEADING) && speed(HEADING + 30.0) < 0.0);
    assert_eq!(speed(HEADING + 60.0), 0.0);
    let content = DndRect::new(0.0, HEADING, 200.0, 360.0);
    assert_eq!(lane.content_rect(), content);
    for (header, height) in [(-5.0, 400.0), (f32::NAN, 400.0), (900.0, 0.0)] {
        assert_eq!(ScrollContainerState { header, ..lane }.content_rect().height, height);
    }
}

#[test]
fn containers_that_say_they_are_in_each_other_do_not_hang() {
    let mut engine = DragDropEngine::new(DragDropConfig::default());
    for (id, parent) in [(LEFT, RIGHT), (RIGHT, LEFT), (PAGE, PAGE)] {
        let scroll = ScrollContainerState { allow_y: true, ..ScrollContainerState::new(id) };
        let container = ContainerDescriptor { parent_container: Some(parent), scroll: Some(scroll), ..ContainerDescriptor::new(id, "") };
        engine.register_container(container);
        engine.update_container_rect(id, DndRect::new(0.0, 0.0, 100.0, 100.0));
        engine.update_container_scroll(id, 0.0, 10.0, 0.0, 500.0);
    }
    engine.register_item(ItemDescriptor { rect: DndRect::new(0.0, 50.0, 10.0, 10.0), ..ItemDescriptor::new(card("a", 0), PAGE, 0, "") });
    assert_eq!(rect_of(&engine, card("a", 0)).y, 40.0);
}

#[test]
fn a_lane_that_goes_away_takes_its_scroll_position_with_it() {
    let mut engine = board();
    engine.update_container_scroll(PAGE, 50.0, 0.0, 800.0, 0.0);
    assert_eq!(rect_of(&engine, card("right", 0)).x, 150.0);
    engine.unregister_container(PAGE, 100);
    assert_eq!(rect_of(&engine, card("right", 0)).x, 200.0);
}

/// In a window that is very low, there is only the heading of a lane.
#[test]
fn no_card_can_be_hit_where_there_is_only_room_for_the_heading() {
    let mut engine = board();
    engine.update_container_rect(RIGHT, DndRect::new(200.0, 0.0, 200.0, HEADING - 5.0));
    press(&mut engine, card("left", 0), at(50.0, 90.0), 0);
    drag(&mut engine, at(250.0, 30.0), 16);
    assert_eq!(engine.active_target().map(|hit| (hit.container, hit.item)), Some((RIGHT, None)));
    drag(&mut engine, at(250.0, 90.0), 32);
    assert_eq!(over(&engine), None, "it is below the lane, where nothing is");
}

/// The id of a card says in which lane it is, so it has another one after a drop.
#[test]
fn a_card_flies_to_the_place_that_it_has_under_its_new_id() {
    for is_there in [false, true] {
        let mut engine = board();
        press(&mut engine, card("left", 0), at(50.0, 90.0), 0);
        drag(&mut engine, at(250.0, 190.0), 16);
        assert!(matches!(engine.pointer_up(1, at(250.0, 190.0), 32), Some(DndEvent::DragEnd { to_container: RIGHT, .. })));
        let new = DndItemId::of("new");
        let laid_out = DndRect::new(200.0, HEADING + 900.0, 200.0, 100.0);
        let register = |engine: &mut DragDropEngine| {
            engine.register_item(ItemDescriptor::new(new, RIGHT, 9, "new"));
            engine.update_item_rect(new, laid_out);
        };
        // The lane is sorted, so the card is further down than where people let go of it.
        if is_there {
            register(&mut engine);
            engine.lands_as(new);
        } else {
            engine.lands_as(new);
            register(&mut engine);
        }
        let mut steps = Vec::new();
        for ms in (48..2_000).step_by(16) {
            let pose = engine.overlay_pose();
            if pose.visible {
                assert_eq!(pose.item, new);
                steps.push(pose.rect.y);
            }
            engine.tick(ms, &mut []);
        }
        let end = steps.last().copied().expect("it flies");
        assert!((end - laid_out.y).abs() < 2.0, "{is_there}: {end}");
    }
}

/// Nobody holds anything most of the time. Where things are is only looked up when somebody does.
#[test]
fn what_changed_while_nobody_held_anything_is_right_from_the_first_press() {
    let mut engine = board();
    for step in 1..=9 {
        engine.update_container_scroll(LEFT, 0.0, 100.0 * step as f32, 0.0, 2_040.0);
    }
    engine.unregister_item(card("right", 0), 0);
    engine.update_item_rect(card("right", 1), DndRect::new(200.0, HEADING, 200.0, 100.0));
    engine.set_outer_scroll(Some(at(0.0, 30.0)), 0);
    assert_eq!(rect_of(&engine, card("left", 9)).y, HEADING - 30.0);
    press(&mut engine, card("left", 9), at(50.0, 60.0), 0);
    drag(&mut engine, at(250.0, 60.0), 16);
    assert_eq!((hand(&engine).y, over(&engine)), (HEADING - 30.0, Some(card("right", 1))));
}
