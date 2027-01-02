//! Words in the lines of a paragraph say how large they are and where they stand.

use super::*;
use nativeview_tables::tables::{Display, Transform};

type Told = Vec<(NodeId, f32, f32, f32, f32)>;

/// A paragraph with `before`, words that are listened to, and `after` in it, in a pane that scrolls.
struct Page {
    store: NodeStore,
    changes: ChangeSet,
    backend: WebBackend,
    root: web_sys::Element,
    pane: NodeId,
    paragraph: NodeId,
    before: NodeId,
    words: NodeId,
}

impl Page {
    async fn new(id: &str, words: &str) -> Self {
        let root = make_mount_container(id);
        root.set_attribute("style", "position:relative;margin:30px 0 0 20px;font:16px/20px monospace").expect("style");
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let mut backend = WebBackend::mount_into(root.clone());
        let mut tx = store.tx();
        let [pane, paragraph, before, own, after, tail] = [(); 6].map(|()| tx.create());
        tx.set_children(NodeId::ROOT, &[pane]);
        tx.set_children(pane, &[paragraph, tail]);
        tx.set_children(paragraph, &[before, own, after]);
        tx.edit::<Layout>(pane).width(Length::points(400.0)).height(Length::points(200.0));
        tx.edit::<Scroll>(pane).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(paragraph).width(Length::points(300.0)).height(Length::points(120.0)).flex_shrink(0.0);
        tx.edit::<Layout>(tail).width(Length::points(10.0)).height(Length::points(900.0)).flex_shrink(0.0);
        tx.edit::<TextContent>(paragraph).text("");
        tx.edit::<TextContent>(before).text("A sentence before it ");
        tx.edit::<TextContent>(own).text(words);
        tx.edit::<Layout>(own).listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<TextContent>(after).text(" and one that goes on behind it.");
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("mount");
        let mut page = Self { store, changes, backend, root, pane, paragraph, before, words: own };
        wait_frames(3).await;
        let style = web_sys::window().expect("window").get_computed_style(&page.element(own)).expect("style").expect("style");
        assert_eq!(style.get_property_value("display").as_deref(), Ok("inline"), "the words are in the lines");
        let told = page.told();
        assert_eq!(told, page.real(), "told once, at mount");
        page
    }

    fn told(&mut self) -> Told {
        drain_layout_events(&mut self.backend).into_iter().map(|(n, x, y, w, h)| (n, r(x), r(y), r(w), r(h))).collect()
    }

    fn element(&self, id: NodeId) -> web_sys::Element {
        self.root.query_selector(&format!("[data-nv-id=\"{}\"]", id.raw())).expect("query").expect("element")
    }

    /// Where the words are now, without scrolling, as a box reports it.
    fn real(&self) -> Told {
        let (at, root) = (self.element(self.words).get_bounding_client_rect(), self.root.get_bounding_client_rect());
        let scrolled = f64::from(self.element(self.pane).scroll_top());
        let (x, y) = (at.left() - root.left(), at.top() - root.top() + scrolled);
        vec![(self.words, r(x as f32), r(y as f32), r(at.width() as f32), r(at.height() as f32))]
    }

    async fn change(&mut self, edit: impl FnOnce(&mut nativeview_store::Transaction<'_>, &Ids)) {
        let ids = Ids { paragraph: self.paragraph, before: self.before, words: self.words };
        let mut tx = self.store.tx();
        edit(&mut tx, &ids);
        tx.commit_into(&mut self.changes);
        self.backend.commit(&self.store, &self.changes).expect("commit");
        wait_frames(3).await;
    }
}

struct Ids {
    paragraph: NodeId,
    before: NodeId,
    words: NodeId,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.root.remove();
    }
}

/// Places of a box count in whole pixels (`offsetTop`), those of a line do not.
fn r(px: f32) -> f32 {
    px.round()
}

#[wasm_bindgen_test]
async fn words_tell_their_size_and_follow_the_lines_of_their_paragraph() {
    let mut page = Page::new("nv-lo-inline-narrow", "some words").await;
    let first = page.real();
    assert!(first[0].3 > 40.0 && first[0].4 > 10.0, "a real size: {first:?}");

    // Nothing else is observed here, and the words keep their size.
    page.change(|tx, ids| { tx.edit::<Layout>(ids.paragraph).width(Length::points(220.0)); }).await;
    assert_ne!(page.real(), first, "the words are in another place");
    assert_eq!(page.told(), page.real());

    page.change(|tx, ids| { tx.edit::<Visual>(ids.paragraph).opacity(0.5); }).await;
    assert_eq!(page.told(), [], "nothing moved");
}

#[wasm_bindgen_test]
async fn words_follow_the_text_before_them_in_a_paragraph_of_the_same_size() {
    let mut page = Page::new("nv-lo-inline-before", "some words").await;
    let (first, size) = (page.real(), page.element(page.paragraph).get_bounding_client_rect().height());
    for (before, moves) in [("Now a sentence that is a good deal longer than it was ", true), ("A sentence before it ", true), ("A sentence before me ", false)] {
        page.change(|tx, ids| { tx.edit::<TextContent>(ids.before).text(before); }).await;
        assert_eq!(page.element(page.paragraph).get_bounding_client_rect().height(), size);
        let expected = if moves { page.real() } else { vec![] };
        assert_eq!(page.told(), expected, "{before}");
    }
    assert_eq!(page.real(), first);
}

#[wasm_bindgen_test]
async fn words_on_two_lines_tell_the_box_around_both() {
    let mut page = Page::new("nv-lo-inline-lines", "a few more words that do not fit into what is left of the line").await;
    let all = page.real();
    assert!(all[0].4 >= 40.0, "two lines: {all:?}");
    page.change(|tx, ids| { tx.edit::<TextContent>(ids.words).text("few words"); }).await;
    assert_eq!(page.told(), page.real());
    assert!(page.real()[0].4 < all[0].4);
}

#[wasm_bindgen_test]
async fn words_count_from_the_content_of_a_pane_and_before_transforms() {
    let mut page = Page::new("nv-lo-inline-scroll", "some words").await;
    let unscrolled = page.real();
    page.element(page.pane).set_scroll_top(45);
    wait_frames(3).await;
    assert_eq!(page.told(), [], "scrolling moves no box");
    assert_eq!(page.real(), unscrolled);
    page.change(|tx, ids| { tx.edit::<Layout>(ids.paragraph).width(Length::points(220.0)); }).await;
    let narrow = page.real();
    assert_eq!(page.told(), narrow, "scrolled");
    // A transform of the paragraph changes nothing, also not for a place that is read with it.
    page.change(|tx, ids| { tx.edit::<Transform>(ids.paragraph).scale_x(2.0).scale_y(2.0); }).await;
    assert_eq!(page.told(), []);
    page.change(|tx, ids| { tx.edit::<Layout>(ids.paragraph).width(Length::points(300.0)); }).await;
    assert_eq!(page.told(), unscrolled);
}

#[wasm_bindgen_test]
async fn words_that_become_a_box_or_go_away_are_told_once_and_then_left_alone() {
    let mut page = Page::new("nv-lo-inline-ends", "some words").await;
    page.change(|tx, ids| { tx.edit::<Layout>(ids.words).display(Display::None); }).await;
    let told = page.told();
    assert!(told.len() <= 1 && told.iter().all(|t| (t.3, t.4) == (0.0, 0.0)), "hidden: {told:?}");
    page.change(|tx, ids| {
        tx.detach::<Layout>(ids.words);
        tx.edit::<Layout>(ids.words).listeners(EventSet::one(LayoutEvent::Resize));
    })
    .await;
    let real = page.real();
    let sizes: Vec<_> = drain_all_layout_events(&mut page.backend).into_iter().map(|(n, kind, _, _, w, h)| (n, kind, r(w), r(h))).collect();
    assert_eq!(sizes, [(page.words, LayoutEvent::Resize, real[0].3, real[0].4)]);
    page.change(|tx, ids| { tx.edit::<Layout>(ids.words).listeners(EventSet::EMPTY); }).await;
    assert!(!page.backend.has_layout_observer());
    page.change(|tx, ids| { tx.edit::<Layout>(ids.paragraph).width(Length::points(220.0)); }).await;
    assert_eq!(drain_all_layout_events(&mut page.backend), []);
}
