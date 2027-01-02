//! `AnchoredMargin` in a pane of its own: where its notes are seen while the text or the pane scrolls, and when it changes
//! between the pane and the text.

use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, InteractionEvent, Key64};
use nativeview_engine::StoreBackend;
use nativeview_motion::{Motion, ScrollAnimations, ScrollTimelineSource};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_ui::components::passage_links::{LinkSide, PassageLinks, use_passage_links};
use nativeview_ui::components::reading::{AnchoredMargin, AnchoredMarginEntry, MarginListRule};
use nativeview_view::{AnyView, Node, Portal, PortalKey, PortalTarget, Show, View};

use crate::common::UiHarness;

const TEXTS: [(&str, LinkSide); 2] = [("text", LinkSide::Start), ("other", LinkSide::End)];

#[derive(Clone, Copy)]
struct Page {
    side: LocalSignal<LinkSide>,
    detached: LocalSignal<bool>,
    rest_at_top: LocalSignal<bool>,
    active: LocalSignal<Option<String>>,
    /// What stands above the pane.
    above: LocalSignal<f32>,
    note_height: LocalSignal<f32>,
}

fn block(height: f32) -> Node {
    Node::new().style(TypedStyle::new().width_pct(100.0).height_px(height).flex_shrink(0.0))
}

/// Thirty blocks of 100 in a surface of 600 high.
fn text(links: PassageLinks, (name, side): (&'static str, LinkSide), beside: impl View + 'static) -> Node {
    let mut blocks = Node::new().style(TypedStyle::col().flex_1());
    for i in 0..30 {
        blocks = blocks.child(links.passage(side, format!("b{i}"), block(100.0).test_id(format!("{name}-b{i}"))));
    }
    let row = Node::new().style(TypedStyle::row().width_pct(100.0)).child(blocks).child(beside);
    let surface = Node::new().test_id(name).style(TypedStyle::col().width_px(300.0).height_px(600.0).flex_shrink(0.0));
    links.surface(side, surface.child(links.content(side, row)))
}

fn page(rule: MarginListRule, out: Rc<std::cell::OnceCell<Page>>) -> impl View {
    let page = Page {
        side: LocalSignal::new(LinkSide::Start),
        detached: LocalSignal::new(true),
        rest_at_top: LocalSignal::new(false),
        active: LocalSignal::new(None),
        above: LocalSignal::new(0.0),
        note_height: LocalSignal::new(40.0),
    };
    let _ = out.set(page);
    let links = use_passage_links();
    let place = PortalKey::unique();
    let target = move |is_pane: bool| {
        Show::new(move || page.detached.get() == is_pane, move || AnyView::new(PortalTarget::new(place)))
    };
    let entries: Vec<_> = ["b1", "b2", "b20"]
        .iter()
        .enumerate()
        .map(|(i, key)| {
            AnchoredMarginEntry::new(format!("n{i}"), *key, move |_| {
                AnyView::new(Node::new().style(move || TypedStyle::new().height_px(page.note_height.get())))
            })
        })
        .collect();
    let margin = AnchoredMargin::builder()
        .links(links)
        .side(move || page.side.get())
        .entries(entries)
        .active(move || page.active.get())
        .rest_at_top(move || page.rest_at_top.get())
        .detached(move || page.detached.get())
        .list_when(rule)
        .width_px(100.0)
        .test_id("margin")
        .build();
    let above = Node::new().style(move || TypedStyle::new().height_px(page.above.get()).flex_shrink(0.0));
    let pane = Node::new().style(TypedStyle::col().width_px(150.0).height_px(500.0).min_height_px(0.0)).child(target(true));
    Node::new()
        .style(TypedStyle::row())
        .child(text(links, TEXTS[0], target(false)))
        .child(text(links, TEXTS[1], Node::new()))
        .child(Node::new().style(TypedStyle::col()).child(above).child(pane))
        .child(Portal::new(place, margin))
}

fn mount() -> (UiHarness, Page) {
    mount_with(MarginListRule::Media(MediaQuery::max_width(1)))
}

fn mount_with(rule: MarginListRule) -> (UiHarness, Page) {
    let slot: Rc<std::cell::OnceCell<Page>> = Rc::default();
    let filled = Rc::clone(&slot);
    let mut h = UiHarness::new(move || page(rule, filled));
    settle(&mut h);
    (h, *slot.get().expect("mounted"))
}

fn settle(h: &mut UiHarness) {
    for _ in 0..5 {
        h.render();
        let mut batch = EventBatchBuf::new();
        h.backend.drain_events(&mut batch);
        h.dispatch_events(batch.as_validated());
    }
    h.render();
}

fn act(h: &mut UiHarness, f: impl FnOnce()) {
    h.surface.in_root_scope(f);
    settle(h);
}

fn scroll(h: &mut UiHarness, node: NodeId, y: f32) {
    h.backend.scene_mut().set_scroll_offset_clamped(h.surface.store(), node, 0.0, y);
    let y = h.backend.scene().scroll_offset(node).1;
    let mut batch = EventBatchBuf::new();
    let timestamp = nativeview_abi::TimestampUs(h.next_ts());
    let surface = nativeview_abi::SurfaceId::ROOT;
    batch.push_scroll(nativeview_abi::ScrollEventInput { surface, node, timestamp, x: 0.0, y, content_width: 300.0, content_height: 3_000.0 });
    h.dispatch_events(batch.as_validated());
    settle(h);
}

/// The node that the margin scrolls in.
fn own(h: &UiHarness) -> NodeId {
    h.find("margin-scroll")
}

fn point(h: &mut UiHarness, kind: InteractionEvent) {
    h.pointer_event("margin-scroll", kind, 0.0, 0.0, 0, false);
    settle(h);
}

/// Where a note is seen: its place, what scrolls around it, and how far it follows the text.
fn seen(h: &UiHarness, note: usize) -> f32 {
    let id = h.find(&format!("margin-item-n{note}"));
    let store = h.surface.store();
    let mut y = h.backend.scene().visual_rect_of(store, id).expect("shown").y;
    let mut node = id;
    while let Some(parent) = store.parent(node) {
        node = parent;
        let Some(row) = store.try_row::<Motion>(node) else { continue };
        let Some(specs) = store.resource::<ScrollAnimations>(row.scroll_animations()) else { continue };
        for spec in specs.iter() {
            let ScrollTimelineSource::Named { name, start, end, .. } = spec.timeline() else { panic!("another timeline") };
            let named = |text: &str| h.find(text);
            let text = TEXTS.map(|(text, _)| named(text)).into_iter().find(|&text| Key64(store.row::<Motion>(text).scroll_name()) == name);
            let offset = h.backend.scene().scroll_offset(text.expect("one of the texts")).1;
            y += spec.evaluate_at(((offset - start) / (end - start)).clamp(0.0, 1.0));
        }
    }
    y
}

fn block_y(h: &UiHarness, id: &str) -> f32 {
    h.backend.scene().visual_rect_of(h.surface.store(), h.find(id)).expect("shown").y
}

#[track_caller]
fn assert_level(h: &UiHarness, text: &str, why: &str) {
    for (note, key) in ["b1", "b2", "b20"].iter().enumerate() {
        let (note, words) = (seen(h, note), block_y(h, &format!("{text}-{key}")));
        assert!((note - words).abs() < 0.5, "{why}: the note is at {note}, its words at {words}");
    }
}

#[test]
fn the_notes_stand_level_with_their_words_and_follow_them() {
    let (mut h, page) = mount();
    assert_level(&h, "text", "at the top");
    for above in [0.0, 30.0] {
        act(&mut h, || page.above.set(above));
        for y in [0.0, 130.0, 1_900.0, 2_400.0] {
            let text = h.find("text");
            scroll(&mut h, text, y);
            assert_level(&h, "text", &format!("scrolled by {y}, in a pane {above} lower"));
        }
    }
}

#[test]
fn a_scroll_of_the_text_writes_nothing() {
    let (mut h, _) = mount();
    let text = h.find("text");
    scroll(&mut h, text, 100.0);
    h.scroll("text", 300.0);
    h.render();
    assert!(h.surface.last_changes().is_empty());
}

#[test]
fn another_text_has_the_margin() {
    let (mut h, page) = mount();
    let other = h.find("other");
    scroll(&mut h, other, 700.0);
    let note = h.find("margin-item-n1");
    act(&mut h, || page.side.set(LinkSide::End));
    assert_level(&h, "other", "the other text is the active one");
    assert_eq!(h.find("margin-item-n1"), note, "the same note");
    scroll(&mut h, other, 800.0);
    assert_level(&h, "other", "it follows it");
}

#[test]
fn a_person_scrolls_the_margin_by_hand_until_the_text_moves_again() {
    let (mut h, page) = mount();
    let text = h.find("text");
    by_hand(&mut h, text);
    scroll(&mut h, text, 0.0);
    // Beside the text the margin does not scroll at all.
    for is_pane in [false, true] {
        act(&mut h, || page.detached.set(is_pane));
    }
    by_hand(&mut h, text);
}

fn by_hand(h: &mut UiHarness, text: NodeId) {
    scroll(h, text, 500.0);
    let before = seen(h, 1);
    point(h, InteractionEvent::PointerEnter);
    assert_eq!(seen(h, 1), before, "coming to it moves nothing");
    point(h, InteractionEvent::PointerLeave);
    assert_eq!(seen(h, 1), before, "nor does leaving");
    point(h, InteractionEvent::PointerEnter);
    let own = own(h);
    scroll(h, own, 100.0);
    assert_eq!(seen(h, 1), before + 400.0, "back up to the first notes");
    point(h, InteractionEvent::PointerLeave);
    assert_eq!(seen(h, 1), before + 400.0, "it stays there");
    scroll(h, text, 510.0);
    assert_level(h, "text", "the text leads again");
}

#[test]
fn notes_that_go_on_below_the_text_can_be_reached() {
    let (mut h, page) = mount();
    act(&mut h, || page.note_height.set(1_500.0));
    point(&mut h, InteractionEvent::PointerEnter);
    let own = own(&h);
    scroll(&mut h, own, 100_000.0);
    let last = h.backend.layout_of(h.find("margin-item-n2")).expect("laid out");
    assert_eq!(seen(&h, 2) + last.height, 500.0 + 8.0, "the last note ends where the pane ends, and its gap after it");
    assert!(h.backend.scene().scroll_offset(own).1 > 3_000.0, "further than the text");
}

#[test]
fn the_first_note_rests_until_one_is_active() {
    let (mut h, page) = mount();
    act(&mut h, || page.rest_at_top.set(true));
    let text = h.find("text");
    scroll(&mut h, text, 1_900.0);
    assert_eq!(seen(&h, 0), 16.0);
    act(&mut h, || page.active.set(Some("b20".into())));
    assert_eq!(seen(&h, 2), block_y(&h, "text-b20"), "the active one is level with its words");
    act(&mut h, || page.active.set(None));
    assert_eq!(seen(&h, 0), 16.0);
}

#[test]
fn a_margin_that_changes_between_the_text_and_a_pane_is_seen_where_it_was() {
    for rest in [false, true] {
        for (y, by_hand) in [(0.0, 0.0), (130.0, 0.0), (1_000.0, 0.0), (1_000.0, 60.0)] {
            if by_hand > 0.0 && !rest {
                continue;
            }
            let (mut h, page) = mount();
            act(&mut h, || {
                page.rest_at_top.set(rest);
                page.detached.set(false);
            });
            let (text, own) = (h.find("text"), own(&h));
            scroll(&mut h, text, y);
            if by_hand > 0.0 {
                scroll(&mut h, own, by_hand);
            }
            let notes = [0, 1, 2].map(|note| (h.find(&format!("margin-item-n{note}")), seen(&h, note)));
            for is_pane in [true, false] {
                act(&mut h, || page.detached.set(is_pane));
                let now = [0, 1, 2].map(|note| (h.find(&format!("margin-item-n{note}")), seen(&h, note)));
                assert_eq!(now, notes, "rest {rest}, text at {y}, by hand {by_hand}, in a pane {is_pane}");
            }
        }
    }
}

#[test]
fn in_a_drawer_the_notes_are_a_list_that_follows_nothing() {
    let (mut h, _) = mount_with(MarginListRule::Media(MediaQuery::max_width(2_000)));
    let tops = |h: &UiHarness| [0, 1, 2].map(|note| seen(h, note));
    assert_eq!(tops(&h), [0.0, 48.0, 96.0]);
    let text = h.find("text");
    scroll(&mut h, text, 500.0);
    assert_eq!(tops(&h), [0.0, 48.0, 96.0]);
}
