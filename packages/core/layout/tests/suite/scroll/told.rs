//! What a container tells those who listen to it when nobody scrolled it. A browser says the same.

use nativeview_abi::{EventBatchBuf, EventFlags, EventSet, LayoutEvent, ScrollEvent, SurfaceId, TimestampUs};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::tables::{Accessibility, AriaRole, Direction, Interaction, Layout, Scroll, ScrollAxes};

use super::core::{make_single_scroller, request, resize_content};

/// Whoever listens hears where the container is, and that it does not stay there.
#[test]
fn a_container_says_that_it_waits() {
    for (is_held, content) in [(true, 300.0), (false, 300.0), (true, 2000.0)] {
        let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, content);
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc)
            .requested_scroll_y(Some(700.0))
            .requested_scroll_seq(1)
            .requested_scroll_held_seq(u32::from(is_held))
            .listeners(EventSet::one(ScrollEvent::Scroll));
        tx.commit_into(&mut changes);
        scene.commit_frame(&store, &changes);
        let mut out = EventBatchBuf::new();
        scene.push_changed_layout_events(&store, &changes, SurfaceId::ROOT, TimestampUs(1), &mut out);
        let events = out.as_validated();
        let told: Vec<_> = events.iter().map(|e| (e.y(), e.flags().contains(EventFlags::SCROLL_HELD))).collect();
        assert_eq!(told, [(f32::min(700.0, content - 200.0), is_held && content < 900.0)], "{is_held} {content}");
    }
}

/// Every container that says something, where it is, and whether it waits.
fn told_all(
    scene: &mut LaidOutScene<TaffyStoreLayout>, store: &NodeStore, changes: &ChangeSet,
) -> Vec<(NodeId, (f32, f32), bool)> {
    let mut out = EventBatchBuf::new();
    let count = scene.push_changed_layout_events(store, changes, SurfaceId::ROOT, TimestampUs(1), &mut out);
    let is_held = |flags: EventFlags| flags.contains(EventFlags::SCROLL_HELD);
    let told: Vec<_> = out.as_validated().iter().map(|e| (e.node(), (e.x(), e.y()), is_held(e.flags()))).collect();
    assert_eq!(count, told.len());
    told
}

fn told(scene: &mut LaidOutScene<TaffyStoreLayout>, store: &NodeStore, changes: &ChangeSet) -> Vec<(NodeId, f32)> {
    told_all(scene, store, changes).into_iter().map(|(node, (_, y), _)| (node, y)).collect()
}

/// A frame passes without news, so nothing that the app asks for next answers an event.
fn hear_nothing(scene: &mut LaidOutScene<TaffyStoreLayout>, store: &NodeStore) {
    assert_eq!(told(scene, store, &ChangeSet::default()), []);
}

/// A container that people have scrolled to 700, with content for 2000.
fn scrolled(listens: bool) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, NodeId) {
    let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 2000.0);
    let mut changes = ChangeSet::default();
    if listens {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc).listeners(EventSet::one(ScrollEvent::Scroll));
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);
    let first = if listens { vec![(sc, 0.0)] } else { vec![] };
    assert_eq!(told(&mut scene, &store, &changes), first);
    hear_nothing(&mut scene, &store);
    scene.set_scroll_offset_clamped(&store, sc, 0.0, 700.0);
    (store, scene, sc)
}

#[test]
fn a_container_says_where_shorter_content_moved_it() {
    for listens in [true, false] {
        let (mut store, mut scene, sc) = scrolled(listens);
        // It still fits.
        let changes = resize_content(&mut store, sc, 1000.0);
        scene.commit_frame(&store, &changes);
        assert_eq!(told(&mut scene, &store, &changes), []);
        // There are two commits before anybody asks. It says where it is now, and only once.
        for height in [800.0, 500.0] {
            let changes = resize_content(&mut store, sc, height);
            scene.commit_frame(&store, &changes);
        }
        let expected = if listens { vec![(sc, 300.0)] } else { vec![] };
        let changes = ChangeSet::default();
        assert_eq!(told(&mut scene, &store, &changes), expected);
        assert_eq!(told(&mut scene, &store, &changes), []);
    }
}

/// Whoever asked knows already.
#[test]
fn a_container_does_not_repeat_a_request() {
    let (mut store, mut scene, sc) = scrolled(true);
    for (seq, y) in [(1, 40.0), (2, 40.0), (3, 1_800.0), (4, 0.0)] {
        let changes = request(&mut store, sc, seq, y, false);
        scene.commit_frame(&store, &changes);
        assert_eq!(scene.scroll_offset(sc).1, y);
        assert_eq!(told(&mut scene, &store, &changes), []);
    }
}

/// An app that asks for a place that is not there hears where the container is, also if that did not move it.
#[test]
fn a_container_says_where_it_is_if_it_cannot_go_there() {
    type Asked = (Option<f32>, Option<f32>);
    let down: &[(Asked, (f32, f32), bool)] = &[
        ((None, Some(9_000.0)), (0.0, 1_800.0), true),
        ((None, Some(9_000.0)), (0.0, 1_800.0), true),
        ((None, Some(1_800.0)), (0.0, 1_800.0), false),
        ((None, Some(-5.0)), (0.0, 0.0), true),
        ((None, Some(-5.0)), (0.0, 0.0), true),
        ((Some(50.0), Some(30.0)), (0.0, 30.0), true),
        ((Some(0.0), Some(30.0)), (0.0, 30.0), false),
        ((Some(f32::NAN), Some(31.0)), (0.0, 31.0), false),
    ];
    let from_the_right: &[(Asked, (f32, f32), bool)] = &[
        ((Some(-100.0), None), (-100.0, 0.0), false),
        ((Some(100.0), None), (0.0, 0.0), true),
        ((Some(100.0), None), (0.0, 0.0), true),
        ((Some(-9_000.0), None), (-1_800.0, 0.0), true),
    ];
    for (axes, direction, steps) in
        [(ScrollAxes::Vertical, Direction::Ltr, down), (ScrollAxes::Horizontal, Direction::Rtl, from_the_right)]
    {
        let (width, height) = if axes == ScrollAxes::Vertical { (200.0, 2_000.0) } else { (2_000.0, 200.0) };
        let (mut store, mut scene, sc) = make_single_scroller(axes, 200.0, 200.0, width, height);
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(sc).direction(direction);
        tx.edit::<Scroll>(sc).listeners(EventSet::one(ScrollEvent::Scroll));
        tx.commit_into(&mut changes);
        scene.commit_frame(&store, &changes);
        assert_eq!(told(&mut scene, &store, &changes).len(), 1);
        for (step, &((x, y), at, is_told)) in steps.iter().enumerate() {
            hear_nothing(&mut scene, &store);
            let mut tx = store.tx();
            let seq = step as u32 + 1;
            tx.edit::<Scroll>(sc).requested_scroll_x(x).requested_scroll_y(y).requested_scroll_seq(seq);
            tx.commit_into(&mut changes);
            scene.commit_frame(&store, &changes);
            let expected = if is_told { vec![(sc, at, false)] } else { vec![] };
            assert_eq!(told_all(&mut scene, &store, &changes), expected, "{axes:?}, step {step}");
            assert_eq!(scene.scroll_offset(sc), at, "{axes:?}, step {step}");
        }
    }
}

/// An event says where the container was when it was made. If the app asks for another place while it hears that, it also
/// hears where the container went, once.
#[test]
fn the_last_place_an_app_hears_of_is_where_the_container_is() {
    let (mut store, mut scene, sc) = scrolled(true);
    // Shorter content moves it, and the app answers with a place of its own.
    let changes = resize_content(&mut store, sc, 800.0);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), [(sc, 600.0)]);
    let changes = request(&mut store, sc, 1, 300.0, false);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), [(sc, 300.0)]);
    // What answers a request is no reason to answer the next one: two containers that follow each other come to rest.
    let changes = request(&mut store, sc, 2, 200.0, false);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), []);

    // People scroll, and the app asks in `on_scroll`: for another place, and for the one where it is.
    for (seq, people, asked, answer) in [(3, 250.0, 100.0, vec![(sc, 100.0)]), (4, 260.0, 260.0, vec![])] {
        scene.set_scroll_offset_clamped(&store, sc, 0.0, people);
        let mut out = EventBatchBuf::new();
        scene.push_scroll_events(&store, SurfaceId::ROOT, TimestampUs(1), &[sc], &mut out);
        assert_eq!(out.len(), 1);
        let changes = request(&mut store, sc, seq, asked, false);
        scene.commit_frame(&store, &changes);
        assert_eq!(scene.scroll_offset(sc).1, asked);
        assert_eq!(told(&mut scene, &store, &changes), answer);
        hear_nothing(&mut scene, &store);
    }
}

/// The answer comes together with the new size of another node, and the handler of that node asks for one more place.
#[test]
fn an_answer_among_other_events_can_be_out_of_date_too() {
    let (mut store, mut scene, sc) = scrolled(true);
    let content = store.children(sc)[0];
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(content).listeners(EventSet::one(LayoutEvent::Layout));
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    let _ = told(&mut scene, &store, &changes);
    let changes = resize_content(&mut store, sc, 800.0);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes).last(), Some(&(sc, 600.0)));
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(content).height(Length::points(900.0));
    tx.edit::<Scroll>(sc).requested_scroll_y(Some(300.0)).requested_scroll_seq(1);
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    let heard = told(&mut scene, &store, &changes);
    assert!(heard.len() == 2 && heard.contains(&(sc, 300.0)), "{heard:?}");
    let changes = request(&mut store, sc, 2, 200.0, false);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), [(sc, 200.0)]);
}

/// The app asks for one axis. In the same frame, content that got shorter moves the container along the other one.
#[test]
fn a_container_says_that_it_moved_along_the_axis_that_nobody_asked_for() {
    let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Both, 200.0, 200.0, 900.0, 2_000.0);
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Scroll>(sc).listeners(EventSet::one(ScrollEvent::Scroll));
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    let _ = told(&mut scene, &store, &changes);
    scene.set_scroll_offset_clamped(&store, sc, 0.0, 700.0);
    let content = store.children(sc)[0];
    let mut tx = store.tx();
    tx.edit::<Layout>(content).height(Length::points(500.0));
    tx.edit::<Scroll>(sc).requested_scroll_x(Some(60.0)).requested_scroll_seq(1);
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    assert_eq!(told_all(&mut scene, &store, &changes), [(sc, (60.0, 300.0), false)]);
}

/// Nothing ever comes before the start, so a request that waits for content does not wait there. It is over at once.
#[test]
fn a_container_says_that_it_does_not_wait_where_nothing_comes() {
    let (mut store, mut scene, sc) = scrolled(true);
    let changes = request(&mut store, sc, 1, 0.0, false);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), []);
    let changes = request(&mut store, sc, 2, -30.0, true);
    scene.commit_frame(&store, &changes);
    assert_eq!(told_all(&mut scene, &store, &changes), [(sc, (0.0, 0.0), false)]);
}

/// Whoever asks for a place that is not there yet hears of every step, and when it is there. In between nobody asks again.
#[test]
fn a_container_that_waits_tells_every_step() {
    let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 300.0);
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Scroll>(sc).listeners(EventSet::one(ScrollEvent::Scroll));
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), [(sc, 0.0)]);
    let changes = request(&mut store, sc, 1, 700.0, true);
    scene.commit_frame(&store, &changes);
    assert_eq!(told_all(&mut scene, &store, &changes), [(sc, (0.0, 100.0), true)]);
    for (content, expected) in [
        (600.0, Some((400.0, true))),
        (600.0, None),
        (500.0, Some((300.0, true))),
        (2_000.0, Some((700.0, false))),
        (3_000.0, None),
    ] {
        let changes = resize_content(&mut store, sc, content);
        scene.commit_frame(&store, &changes);
        let expected: Vec<_> = expected.into_iter().map(|(y, waits)| (sc, (0.0, y), waits)).collect();
        assert_eq!(told_all(&mut scene, &store, &changes), expected, "{content}");
    }
}

/// People scroll away from where a container waits, and back. It goes nowhere any more.
#[test]
fn a_container_that_people_scroll_does_not_wait() {
    for by_wheel in [false, true] {
        let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 300.0);
        let mut changes = request(&mut store, sc, 1, 700.0, true);
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc).listeners(EventSet::one(ScrollEvent::Scroll));
        tx.commit_into(&mut changes);
        scene.commit_frame(&store, &changes);
        assert_eq!(told_all(&mut scene, &store, &changes), [(sc, (0.0, 100.0), true)]);
        for dy in [-60.0, 60.0] {
            if by_wheel {
                let _ = scene.apply_scroll_delta(&store, sc, 0.0, dy);
            } else {
                let y = scene.scroll_offset(sc).1 + dy;
                scene.set_scroll_offset_clamped(&store, sc, 0.0, y);
            }
        }
        assert_eq!(scene.scroll_offset(sc).1, 100.0);
        let changes = resize_content(&mut store, sc, 2_000.0);
        scene.commit_frame(&store, &changes);
        assert_eq!(told_all(&mut scene, &store, &changes), [], "{by_wheel}");
        assert_eq!(scene.scroll_offset(sc).1, 100.0, "{by_wheel}");
    }
}

/// Content grows at its end, so nothing ever comes before its start.
#[test]
fn a_container_does_not_wait_for_what_lies_before_its_start() {
    let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Both, 200.0, 200.0, 600.0, 600.0);
    let mut changes = ChangeSet::default();
    for (seq, (x, y), at, waits) in [(1, (-30.0, -5.0), (0.0, 0.0), false), (2, (900.0, -5.0), (400.0, 0.0), true)] {
        let mut tx = store.tx();
        tx.edit::<Scroll>(sc)
            .listeners(EventSet::one(ScrollEvent::Scroll))
            .requested_scroll_x(Some(x))
            .requested_scroll_y(Some(y))
            .requested_scroll_seq(seq)
            .requested_scroll_held_seq(seq);
        tx.commit_into(&mut changes);
        scene.commit_frame(&store, &changes);
        assert_eq!(told_all(&mut scene, &store, &changes), [(sc, at, waits)]);
    }
}

/// It was moved, and before anybody heard of that, the app asked for another place.
#[test]
fn a_container_says_nothing_about_a_place_that_it_has_left() {
    let (mut store, mut scene, sc) = scrolled(true);
    let changes = resize_content(&mut store, sc, 500.0);
    scene.commit_frame(&store, &changes);
    let changes = request(&mut store, sc, 1, 40.0, false);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), []);
}

/// A box that does not scroll any more is at its start.
#[test]
fn a_container_says_that_it_does_not_scroll_any_more() {
    let (mut store, mut scene, sc) = scrolled(true);
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Scroll>(sc).axes(ScrollAxes::None);
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), [(sc, 0.0)]);
}

/// The next one of the tabs is out of sight. The commit that focuses it scrolls there.
#[test]
fn a_container_says_where_the_focus_moved_it() {
    let (mut store, mut scene, sc) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 400.0);
    let mut changes = ChangeSet::default();
    let first = store.children(sc)[0];
    let mut tx = store.tx();
    let second = tx.create();
    tx.set_children(sc, &[first, second]);
    tx.edit::<Layout>(second).height(Length::points(40.0)).flex_shrink(0.0);
    tx.edit::<Accessibility>(sc).role(Some(AriaRole::TabList));
    tx.edit::<Interaction>(first).focusable(true).tab_index(Some(0));
    tx.edit::<Interaction>(second).focusable(true).tab_index(Some(-1));
    tx.edit::<Scroll>(sc).listeners(EventSet::one(ScrollEvent::Scroll));
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), [(sc, 0.0)]);
    let _ = scene.set_focus_in_store(&store, Some(first), FocusModality::Keyboard);
    let mut tx = store.tx();
    tx.edit::<Interaction>(first).tab_index(Some(-1));
    tx.edit::<Interaction>(second).tab_index(Some(0));
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    let y = scene.scroll_offset(sc).1;
    assert!(y > 0.0, "the second one is in sight");
    assert_eq!(told(&mut scene, &store, &changes), [(sc, y)]);
}

/// Another page has nodes with the same ids. What the last one had to say is not about them.
#[test]
fn a_scene_that_starts_again_has_nothing_to_say() {
    let (mut store, mut scene, sc) = scrolled(true);
    let changes = resize_content(&mut store, sc, 500.0);
    scene.commit_frame(&store, &changes);
    scene.reset();
    let (mut other, _, same) = make_single_scroller(ScrollAxes::Vertical, 200.0, 200.0, 200.0, 2_000.0);
    assert_eq!(same, sc);
    let mut tx = other.tx();
    tx.edit::<Scroll>(same).listeners(EventSet::one(ScrollEvent::Scroll));
    tx.commit_into(&mut ChangeSet::default());
    scene.commit_frame(&other, &ChangeSet::default());
    assert_eq!(told(&mut scene, &other, &ChangeSet::default()), []);
}

#[test]
fn a_container_that_is_gone_says_nothing() {
    let (mut store, mut scene, sc) = scrolled(true);
    let changes = resize_content(&mut store, sc, 100.0);
    scene.commit_frame(&store, &changes);
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.remove(sc);
    tx.commit_into(&mut changes);
    scene.commit_frame(&store, &changes);
    assert_eq!(told(&mut scene, &store, &changes), []);
}
