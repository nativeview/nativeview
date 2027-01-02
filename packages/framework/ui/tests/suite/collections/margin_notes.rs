//! `AnchoredMargin` while its notes change: another text under the same id, and notes that go and come back.

use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, NodeId};
use nativeview_engine::StoreBackend;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::Layout;
use nativeview_test_support::text::{TextScope, subtree_text};
use nativeview_ui::components::passage_links::{LinkSide, use_passage_links};
use nativeview_ui::components::reading::{AnchoredMargin, AnchoredMarginEntry, MarginListRule};
use nativeview_view::{AnyView, Node, Text, View};

use crate::common::UiHarness;

#[derive(Clone, Copy)]
struct Page {
    entries: LocalSignal<Vec<AnchoredMarginEntry>>,
    active: LocalSignal<Option<String>>,
}

fn note(id: &'static str, key: &'static str, text: &'static str, height: f32) -> AnchoredMarginEntry {
    AnchoredMarginEntry::new(id, key, move |_| {
        AnyView::new(Node::new().style(TypedStyle::new().height_px(height)).child(Text(text)))
    })
}

fn page(out: Rc<std::cell::OnceCell<Page>>) -> impl View {
    let entries = vec![note("a", "b0", "first", 40.0), note("b", "b1", "second", 40.0)];
    let page = Page { entries: LocalSignal::new(entries), active: LocalSignal::new(None) };
    let _ = out.set(page);
    let links = use_passage_links();
    let mut blocks = Node::new().style(TypedStyle::col().flex_1());
    for i in 0..4 {
        let block = Node::new().style(TypedStyle::new().width_pct(100.0).height_px(100.0).flex_shrink(0.0));
        blocks = blocks.child(links.passage(LinkSide::Start, format!("b{i}"), block));
    }
    let margin = AnchoredMargin::builder()
        .links(links)
        .entries(move || page.entries.get())
        .active(move || page.active.get())
        .list_when(MarginListRule::Media(MediaQuery::max_width(1)))
        .test_id("margin")
        .build();
    let row = Node::new().style(TypedStyle::row().width_pct(100.0)).child(blocks).child(margin);
    let surface = Node::new().style(TypedStyle::col().width_px(600.0).height_px(400.0));
    links.surface(LinkSide::Start, surface.child(links.content(LinkSide::Start, row)))
}

fn mount() -> (UiHarness, Page) {
    let slot: Rc<std::cell::OnceCell<Page>> = Rc::default();
    let filled = Rc::clone(&slot);
    let mut h = UiHarness::new(move || page(filled));
    settle(&mut h);
    (h, *slot.get().expect("mounted"))
}

fn settle(h: &mut UiHarness) {
    for _ in 0..4 {
        h.render();
        let mut batch = EventBatchBuf::new();
        h.backend.drain_events(&mut batch);
        h.dispatch_events(batch.as_validated());
    }
    h.render();
}

/// Its node, what is in it, and the text.
fn shown(h: &UiHarness, id: &str) -> (NodeId, NodeId, String) {
    let (store, node) = (h.surface.store(), h.find(&format!("margin-item-{id}")));
    (node, store.children(node)[0], subtree_text(store, node, TextScope::All))
}

#[test]
fn another_text_under_the_same_id_is_shown_at_once() {
    for active in [None, Some("b0"), Some("b1")] {
        let (mut h, page) = mount();
        h.surface.in_root_scope(|| page.active.set(active.map(str::to_owned)));
        settle(&mut h);
        let (first, second) = (shown(&h, "a"), shown(&h, "b"));
        change(&h, page, |all| all[0] = note("a", "b0", "edited", 40.0));
        h.render();
        let edited = shown(&h, "a");
        assert_eq!((edited.0, edited.2.as_str()), (first.0, "edited"), "{active:?}: the note stays, with its new text");
        assert_eq!(shown(&h, "b"), second, "{active:?}: the other one is not made again");
    }
}

#[test]
fn a_note_that_comes_back_is_measured_anew() {
    let (mut h, page) = mount();
    // With an active note, the margin places all of them itself.
    h.surface.in_root_scope(|| page.active.set(Some("b0".to_owned())));
    settle(&mut h);
    change(&h, page, |all| drop(all.remove(0)));
    settle(&mut h);
    change(&h, page, |all| all.insert(0, note("a", "b0", "higher", 180.0)));
    h.render();
    let is_placed = |h: &UiHarness| !h.surface.store().row::<Layout>(h.find("margin-item-b")).inset_top().is_auto();
    assert!(!is_placed(&h), "nobody knows yet where it goes: the height is that of an old note");
    settle(&mut h);
    assert!(is_placed(&h));
    let top = |id| h.backend.layout_of(h.find(id)).expect("laid out").y;
    assert!(top("margin-item-b") - top("margin-item-a") >= 180.0);
}

fn change(h: &UiHarness, page: Page, f: impl FnOnce(&mut Vec<AnchoredMarginEntry>)) {
    h.surface.in_root_scope(|| page.entries.with_mut(f));
}
