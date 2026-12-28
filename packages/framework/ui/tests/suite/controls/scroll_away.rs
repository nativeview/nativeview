//! [`ScrollAway`]: the bars go and come, and the content never moves for it.

use std::cell::OnceCell;
use std::rc::Rc;

use nativeview_abi::EventBatchBuf;
use nativeview_engine::StoreBackend;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_ui::ScrollAway;
use nativeview_view::{AnyView, KeyedRemount, Node, ScrollProps};

use crate::common::UiHarness;

#[derive(Clone, Copy)]
struct Probe {
    bars: ScrollAway,
    title_height: LocalSignal<f32>,
    second: LocalSignal<bool>,
}

fn block(id: &'static str, height: impl Fn() -> f32 + 'static) -> Node {
    Node::new().test_id(id).style(move || TypedStyle::new().width_pct(100.0).height_px(height()).flex_shrink(0.0))
}

/// Two bars that slide, one that stays, and a long text.
fn page(make: fn() -> ScrollAway) -> (UiHarness, Probe) {
    let slot: Rc<OnceCell<Probe>> = Rc::default();
    let filled = Rc::clone(&slot);
    let mut h = UiHarness::new(move || {
        let probe = Probe { bars: make(), title_height: LocalSignal::new(40.0), second: LocalSignal::new(true) };
        let _ = filled.set(probe);
        let bars = probe.bars;
        Node::new()
            .test_id("frame")
            .style(TypedStyle::new().flex_col().width_px(400.0).height_px(600.0).position_relative().overflow_clip())
            .child(bars.bar(0, block("title", move || probe.title_height.get())))
            .child(KeyedRemount::new(
                move || probe.second.get(),
                move |there: &bool| if *there { AnyView::new(bars.bar(1, block("tools", || 30.0))) } else { AnyView::new(()) },
            ))
            .child(bars.staying_bar(2, block("tabs", || 20.0)))
            .child(
                Node::new()
                    .test_id("scroller")
                    .with(ScrollProps::new())
                    .style(move || bars.stop_below(TypedStyle::new().flex_col().width_pct(100.0).flex_grow(1.0).flex_basis_px(0.0).min_height_px(0.0)))
                    .on_scroll(move |cx| bars.scrolled_to(cx.event().y()))
                    .child(Node::new().style(move || bars.room(TypedStyle::new().flex_col().width_pct(100.0).flex_shrink(0.0), 10.0)).child(block("text", || 5000.0))),
            )
    });
    settle(&mut h);
    (h, *slot.get().expect("mounted"))
}

/// Hands the measured sizes back to the application, until nothing moves any more.
fn settle(h: &mut UiHarness) {
    for _ in 0..4 {
        h.render();
        let mut batch = EventBatchBuf::new();
        h.backend.drain_events(&mut batch);
        h.dispatch_events(batch.as_validated());
    }
    h.render();
}

fn covered(h: &UiHarness, probe: Probe) -> f32 {
    h.surface.in_root_scope(|| probe.bars.covered())
}

fn is_away(h: &UiHarness, probe: Probe) -> bool {
    h.surface.in_root_scope(|| probe.bars.is_away())
}

fn top(h: &UiHarness, id: &str) -> f32 {
    h.backend.layout_of(h.find(id)).expect("laid out").y
}

fn read_on(h: &mut UiHarness) {
    for y in [30.0, 60.0, 90.0] {
        h.scroll("scroller", y);
    }
    settle(h);
}

#[test]
fn bars_stack_over_the_content_and_the_content_begins_below_them() {
    let (h, probe) = page(ScrollAway::new);
    assert_eq!(covered(&h, probe), 90.0);
    assert_eq!((top(&h, "title"), top(&h, "tools"), top(&h, "tabs")), (0.0, 40.0, 70.0));
    assert_eq!(top(&h, "scroller"), 0.0, "they take no room");
    assert_eq!(top(&h, "text"), 100.0);
}

#[test]
fn reading_on_moves_the_bars_and_never_the_content() {
    let (mut h, probe) = page(ScrollAway::new);
    let before = (top(&h, "text"), h.backend.layout_of(h.find("scroller")).expect("laid out").height);
    read_on(&mut h);
    assert!(is_away(&h, probe));
    assert_eq!((top(&h, "title"), top(&h, "tools")), (-70.0, -30.0));
    assert_eq!(top(&h, "tabs"), 0.0, "what stays moves up to the edge");
    assert_eq!((top(&h, "text"), h.backend.layout_of(h.find("scroller")).expect("laid out").height), before);
    h.scroll("scroller", 60.0);
    settle(&mut h);
    assert!(!is_away(&h, probe));
    assert_eq!((top(&h, "title"), top(&h, "text")), (0.0, before.0));
}

/// The 70 px that slide out leave an empty strip as long as less than that is scrolled.
#[test]
fn the_bars_stay_until_the_room_kept_free_for_them_is_scrolled_away() {
    let (mut h, probe) = page(ScrollAway::new);
    for y in [20.0, 40.0, 60.0, 70.0] {
        h.scroll("scroller", y);
        settle(&mut h);
        assert_eq!((is_away(&h, probe), top(&h, "title")), (false, 0.0), "scrolled by {y}");
    }
    for y in [85.0, 100.0] {
        h.scroll("scroller", y);
    }
    settle(&mut h);
    assert!(is_away(&h, probe));
    h.scroll("scroller", 69.0);
    settle(&mut h);
    assert_eq!((is_away(&h, probe), top(&h, "title")), (false, 0.0), "back in the room");
}

#[test]
fn bars_that_grow_while_they_are_away_come_back_into_their_larger_room() {
    let (mut h, probe) = page(ScrollAway::new);
    read_on(&mut h);
    h.surface.in_root_scope(|| probe.title_height.set(50.0));
    settle(&mut h);
    assert!(is_away(&h, probe), "80 px slide out, 90 are scrolled");
    h.surface.in_root_scope(|| probe.title_height.set(120.0));
    settle(&mut h);
    assert_eq!((is_away(&h, probe), top(&h, "title")), (false, 0.0), "150 px slide out, 90 are scrolled");
}

#[test]
fn a_bar_that_grows_or_goes_makes_and_leaves_room() {
    let (mut h, probe) = page(ScrollAway::new);
    h.surface.in_root_scope(|| probe.title_height.set(80.0));
    settle(&mut h);
    assert_eq!((covered(&h, probe), top(&h, "tools"), top(&h, "text")), (130.0, 80.0, 140.0));
    h.surface.in_root_scope(|| probe.second.set(false));
    settle(&mut h);
    assert_eq!((covered(&h, probe), top(&h, "tabs"), top(&h, "text")), (100.0, 80.0, 110.0));
}

#[test]
fn something_new_in_front_brings_the_bars_back() {
    let (mut h, probe) = page(ScrollAway::new);
    read_on(&mut h);
    h.surface.in_root_scope(|| probe.bars.show());
    settle(&mut h);
    assert_eq!((is_away(&h, probe), top(&h, "title")), (false, 0.0));
}

#[test]
fn where_the_query_does_not_hold_the_bars_stand_above_and_stay() {
    let (mut h, _) = page(|| ScrollAway::new().only(MediaQuery::max_width(100)));
    let there = |h: &UiHarness| (top(h, "title"), top(h, "tools"), top(h, "tabs"), top(h, "scroller"), top(h, "text"));
    assert_eq!(there(&h), (0.0, 40.0, 70.0, 90.0, 100.0));
    read_on(&mut h);
    assert_eq!(there(&h), (0.0, 40.0, 70.0, 90.0, 100.0));
}
