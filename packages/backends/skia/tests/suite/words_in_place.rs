//! The place of words in a paragraph: notes level with them ([`AnchorPlacement::Stack`]), and the layout events they get.

use nativeview_abi::{EventBatchBuf, EventSet, LayoutEvent, SurfaceId, TimestampUs};
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{
    AnchorPlacement, FlexDirection, Layout, Position, Responsive, Scroll, ScrollAxes, TextContent, Typography,
};

const LONG: &str = "a first part that is so long that it takes several lines before the words come, ";

struct Page {
    store: NodeStore,
    backend: SkiaBackend,
    before: NodeId,
    words: NodeId,
    notes: [NodeId; 2],
}

/// A paragraph of a fixed size with some words that are an anchor, and a margin with a note for them and one without.
fn page(before: &str) -> Page {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 });
    let mut tx = store.tx();
    let [paragraph, first, words, margin, note, other] = std::array::from_fn(|_| tx.create());
    tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
    tx.edit::<Scroll>(NodeId::ROOT).axes(ScrollAxes::Vertical);
    tx.edit::<Layout>(paragraph).width(Length::points(200.0)).height(Length::points(600.0)).flex_shrink(0.0);
    tx.edit::<Typography>(paragraph).font_size(16.0).line_height(Length::points(20.0));
    tx.edit::<TextContent>(paragraph).text("");
    tx.edit::<TextContent>(first).text(before);
    tx.edit::<TextContent>(words).text("words");
    tx.edit::<Responsive>(words).anchor_name("words");
    tx.edit::<Layout>(words).listeners(EventSet::one(LayoutEvent::Layout));
    tx.edit::<Layout>(margin).width(Length::points(100.0));
    for (node, height) in [(note, 30.0), (other, 10.0)] {
        tx.edit::<Layout>(node).position(Position::Absolute).width(Length::points(100.0)).height(Length::points(height));
        tx.edit::<Responsive>(node)
            .anchor_target(if node == note { "words" } else { "nowhere" })
            .anchor_placement(AnchorPlacement::Stack);
    }
    tx.set_children(paragraph, &[first, words]);
    tx.set_children(margin, &[note, other]);
    tx.set_children(NodeId::ROOT, &[paragraph, margin]);
    tx.commit_into(&mut changes);
    let mut page = Page { store, backend, before: first, words, notes: [note, other] };
    page.commit(&changes);
    page
}

impl Page {
    /// Commits, and returns the `y` of each layout event of the words.
    fn commit(&mut self, changes: &ChangeSet) -> Vec<f32> {
        self.backend.commit(&self.store, changes).expect("committed");
        let mut out = EventBatchBuf::new();
        self.backend.push_changed_layout_events(&self.store, changes, SurfaceId::ROOT, TimestampUs(1), &mut out);
        out.as_validated().iter().filter(|event| event.node() == self.words).map(|event| event.y()).collect()
    }

    fn edit(&mut self, f: impl FnOnce(&mut Transaction<'_>)) -> Vec<f32> {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(&mut tx);
        tx.commit_into(&mut changes);
        self.commit(&changes)
    }

    fn set_before(&mut self, text: &str) -> Vec<f32> {
        let before = self.before;
        self.edit(|tx| {
            tx.edit::<TextContent>(before).text(text);
        })
    }

    fn words(&self) -> f32 {
        self.backend.visual_rect_of(&self.store, self.words).expect("the words stand somewhere").y
    }

    fn notes(&self) -> [f32; 2] {
        self.notes.map(|note| self.backend.layout_of(note).expect("laid out").y)
    }
}

#[test]
fn a_note_stands_level_with_words_in_a_line_from_the_first_frame() {
    let page = page(LONG);
    assert!(page.words() >= 40.0, "not in the first line: {}", page.words());
    assert_eq!(page.notes(), [page.words(), page.words() + 30.0]);
}

#[test]
fn words_that_move_inside_of_a_paragraph_of_the_same_size_take_their_note_along() {
    let mut page = page("short ");
    assert_eq!(page.notes(), [0.0, 30.0]);
    let told = page.set_before(LONG);
    let words = page.words();
    assert!(words >= 40.0);
    assert_eq!(page.notes(), [words, words + 30.0]);
    assert_eq!(told, [words], "the words are told once where they stand now");
    assert_eq!(page.set_before("short "), [0.0]);
    assert_eq!(page.notes(), [0.0, 30.0]);
}

#[test]
fn a_change_somewhere_else_tells_the_words_nothing() {
    let mut page = page(LONG);
    let note = page.notes[1];
    let told = page.edit(|tx| {
        tx.edit::<Layout>(note).height(Length::points(12.0));
    });
    assert!(told.is_empty(), "{told:?}");
}

#[test]
fn a_note_keeps_its_place_beside_the_words_while_both_are_scrolled() {
    let mut page = page(LONG);
    let apart = page.notes()[0] - page.words();
    page.backend.apply_scroll_delta(&page.store, NodeId::ROOT, 0.0, 40.0);
    let shown = page.backend.visual_rect_of(&page.store, page.notes[0]).expect("shown").y;
    assert_eq!(shown - page.words(), apart);
    assert!(page.edit(|_| {}).is_empty());
    assert_eq!(page.backend.visual_rect_of(&page.store, page.notes[0]).expect("shown").y, shown);
}
