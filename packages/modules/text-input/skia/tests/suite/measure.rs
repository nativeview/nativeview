//! A field with formatted text is as high as its text: nothing is cut off, and what follows moves.

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::SkiaBackend;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{FlexDirection, Layout, Typography};
use nativeview_text_input::{TextInput, TextInputSpan, TextInputSpans};
use nativeview_text_input_skia::TextInputSkiaSystem;

const LONG: &str = "The full price is due within fourteen days of the invoice being received.";

/// Two fields below each other in a column 200 points wide.
struct Page {
    store: NodeStore,
    backend: SkiaBackend,
    fields: [NodeId; 2],
}

impl Page {
    fn new(text: &str, rich: bool) -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let page = tx.create();
        tx.set_children(NodeId::ROOT, &[page]);
        tx.edit::<Layout>(page)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(200.0));
        let fields = [text, "below"].map(|text| {
            let field = tx.create();
            tx.edit::<Layout>(field)
                .padding_top(Length::points(4.0))
                .padding_bottom(Length::points(4.0))
                .padding_left(Length::points(10.0))
                .padding_right(Length::points(10.0));
            tx.edit::<Typography>(field).font_size(16.0);
            tx.edit::<TextInput>(field)
                .multiline(true)
                .rich(rich)
                .value(text);
            field
        });
        tx.set_children(page, &fields);
        tx.commit_into(&mut changes);
        let mut backend = SkiaBackend::new();
        backend.register_table_system(TextInputSkiaSystem::new());
        let viewport = Viewport {
            width: 300.0,
            height: 600.0,
            scale_factor: 1.0,
        };
        backend.set_viewport(SurfaceId::ROOT, viewport);
        backend.commit(&store, &changes).expect("commit");
        Self {
            store,
            backend,
            fields,
        }
    }

    fn edit(&mut self, f: impl FnOnce(&mut Transaction<'_>, NodeId)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(&mut tx, self.fields[0]);
        tx.commit_into(&mut changes);
        self.backend.commit(&self.store, &changes).expect("commit");
    }

    fn rect(&self, ix: usize) -> LayoutRect {
        let rect = self.backend.visual_rect_of(&self.store, self.fields[ix]);
        rect.expect("rect")
    }

    /// Height of the text of the first field, without the padding.
    fn text_height(&self) -> f32 {
        let (first, below) = (self.rect(0), self.rect(1));
        assert_eq!(below.y, first.y + first.height, "the next one follows it");
        assert_eq!(first.width, 200.0);
        first.height - 8.0
    }
}

#[test]
fn a_field_grows_and_shrinks_with_its_text() {
    let lines = |n: f32| (n * 16.0 * 1.35).ceil();
    let mut page = Page::new("One", true);
    assert_eq!(page.text_height(), lines(1.0));
    page.edit(|tx, field| {
        tx.edit::<TextInput>(field).value(LONG);
    });
    let wrapped = page.text_height();
    assert!(wrapped >= lines(3.0), "{wrapped} for a wrapped text");
    page.edit(|tx, field| {
        tx.edit::<TextInput>(field).value("One\ntwo\n");
    });
    // The caret can stand in the last line, which is empty.
    assert_eq!(page.text_height(), lines(3.0));
    page.edit(|tx, field| {
        tx.edit::<TextInput>(field).value("");
    });
    assert_eq!(page.text_height(), lines(1.0));
}

#[test]
fn bold_letters_need_their_room() {
    let text = "mmmmmmmm ".repeat(8);
    let plain = Page::new(&text, true);
    let before = plain.text_height();
    let mut page = Page::new(&text, true);
    page.edit(|tx, field| {
        let mut spans = TextInputSpans::new();
        spans.push(TextInputSpan::new(0, text.len() as u32).monospace());
        tx.edit::<Typography>(field).font_size(16.0);
        tx.edit::<TextInput>(field).spans(Some(&spans));
    });
    assert_ne!(
        page.text_height(),
        before,
        "formatting alone changes the lines"
    );
}

#[test]
fn a_size_in_the_style_and_a_plain_field_stay() {
    let mut page = Page::new(LONG, true);
    page.edit(|tx, field| {
        tx.edit::<Layout>(field).height(Length::points(50.0));
    });
    assert_eq!(page.rect(0).height, 50.0);
    // A control has the size its style gives it.
    assert_eq!(Page::new(LONG, false).rect(0).height, 8.0);
}
