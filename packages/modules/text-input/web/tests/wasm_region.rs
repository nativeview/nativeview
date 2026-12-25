//! Several fields read as one text in a real browser: one element takes the input, a field keeps
//! what happens inside of it, and the app is asked for everything else.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-text-input-web --target wasm32-unknown-unknown --test wasm_region`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::EventBatchBuf;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{Interaction, TextContent, register_core_tables};
use nativeview_text_input::{
    RegionCommand, RegionSelection, TextCommand, TextInput, TextInputEvent, TextPlace, TextRegion,
    TextRegionEvent, text_input_event,
};
use nativeview_text_input_web::TextInputWebSystem;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{Element, HtmlElement, Node};

wasm_bindgen_test_configure!(run_in_browser);

/// What the app hears. A place is the number of the field and the offset in it.
#[derive(Debug, PartialEq)]
enum Heard {
    Change(usize, String),
    Command(TextCommand, (usize, u32), (usize, u32), String),
    Html(String),
    Moved((usize, u32), (usize, u32)),
}
use Heard::{Change, Command, Html, Moved};

struct Page {
    host: Element,
    store: NodeStore,
    web: WebBackend,
    region: NodeId,
    rows: Vec<NodeId>,
    fields: Vec<NodeId>,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.host.remove();
    }
}

fn document() -> web_sys::Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}

fn selection() -> web_sys::Selection {
    let window = web_sys::window().expect("window");
    let found = window.get_selection().expect("selection");
    found.expect("selection")
}

/// Adds a row with a bullet, which is no text, and a field.
fn block(tx: &mut Transaction<'_>, text: &str) -> (NodeId, NodeId) {
    let (row, bullet, field) = (tx.create(), tx.create(), tx.create());
    tx.edit::<TextContent>(bullet).text("•");
    tx.edit::<TextInput>(field)
        .rich(true)
        .multiline(true)
        .value(text)
        .listen(TextInputEvent::Change);
    tx.set_children(row, &[bullet, field]);
    (row, field)
}

impl Page {
    fn new(texts: &[&str]) -> Self {
        register_core_tables();
        let host = document().create_element("div").expect("div");
        let body = document().body().expect("body");
        body.append_child(&host).expect("append");
        let mut web = WebBackend::mount_into(host.clone());
        web.register_table_system(TextInputWebSystem::new());
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let region = tx.create();
        tx.set_children(NodeId::ROOT, &[region]);
        tx.edit::<Interaction>(region).focusable(true);
        tx.edit::<TextRegion>(region)
            .listen(TextRegionEvent::Command)
            .listen(TextRegionEvent::SelectionChange);
        let (rows, fields): (Vec<_>, Vec<_>) = texts.iter().map(|t| block(&mut tx, t)).unzip();
        tx.set_children(region, &rows);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("commit");
        let page = Self {
            host,
            store,
            web,
            region,
            rows,
            fields,
        };
        page.element().focus().expect("focus");
        page
    }

    fn commit(&mut self, f: impl FnOnce(&mut Transaction<'_>)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(&mut tx);
        tx.commit_into(&mut changes);
        self.web.commit(&self.store, &changes).expect("commit");
    }

    /// Adds a block at the end; `more` may do something in the same commit.
    fn add(&mut self, text: &str, more: impl FnOnce(&mut Transaction<'_>, NodeId)) {
        let (region, mut rows) = (self.region, self.rows.clone());
        let mut field = None;
        self.commit(|tx| {
            let (row, new) = block(tx, text);
            rows.push(row);
            tx.set_children(region, &rows);
            more(tx, new);
            field = Some((row, new));
        });
        let (row, field) = field.expect("added");
        self.rows.push(row);
        self.fields.push(field);
    }

    fn element(&self) -> HtmlElement {
        let found = self.host.query_selector("[contenteditable='true']");
        found.expect("query").expect("region").unchecked_into()
    }

    fn field(&self, ix: usize) -> Element {
        let found = self.host.query_selector_all("[data-nv-rich]").expect("query");
        found.item(ix as u32).expect("field").unchecked_into()
    }

    fn shown(&self) -> Vec<String> {
        let found = self.host.query_selector_all("[data-nv-rich]").expect("query");
        (0..found.length())
            .map(|ix| found.item(ix).and_then(|f| f.text_content()).unwrap_or_default())
            .collect()
    }

    /// The place before byte `at` of a field with one run of plain letters.
    fn place(&self, (ix, at): (usize, u32)) -> (Node, u32) {
        let field = self.field(ix);
        match field.first_child().and_then(|run| run.first_child()) {
            Some(text) => (text, at),
            None => (field.into(), 0),
        }
    }

    fn select(&self, anchor: (usize, u32), focus: (usize, u32)) {
        let ((a, at), (f, to)) = (self.place(anchor), self.place(focus));
        selection().set_base_and_extent(&a, at, &f, to).expect("select");
    }

    /// `beforeinput` as a browser sends it; `true` when it was canceled.
    fn input_with(&self, kind: &str, more: impl FnOnce(&web_sys::InputEventInit)) -> bool {
        let init = web_sys::InputEventInit::new();
        init.set_bubbles(true);
        init.set_composed(true);
        init.set_cancelable(true);
        init.set_input_type(kind);
        more(&init);
        let event = web_sys::InputEvent::new_with_event_init_dict("beforeinput", &init);
        !self.fire(&event.expect("event"))
    }

    fn input(&self, kind: &str, data: Option<&str>) -> bool {
        self.input_with(kind, |init| init.set_data(data))
    }

    fn fire(&self, event: &web_sys::Event) -> bool {
        self.element().dispatch_event(event).expect("dispatch")
    }

    fn compose(&self, name: &str, data: &str) {
        let init = web_sys::CompositionEventInit::new();
        init.set_bubbles(true);
        init.set_composed(true);
        init.set_data(data);
        let event = web_sys::CompositionEvent::new_with_event_init_dict(name, &init);
        self.fire(&event.expect("event"));
    }

    fn undo_key(&self, shift: bool) -> bool {
        let init = web_sys::KeyboardEventInit::new();
        init.set_bubbles(true);
        init.set_composed(true);
        init.set_cancelable(true);
        init.set_key("z");
        init.set_meta_key(true);
        init.set_shift_key(shift);
        let event = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init);
        !self.fire(&event.expect("event"))
    }

    /// Copies or cuts; the plain text on the clipboard afterwards.
    fn clip(&self, name: &str) -> String {
        let data = web_sys::DataTransfer::new().expect("data");
        let init = web_sys::ClipboardEventInit::new();
        init.set_bubbles(true);
        init.set_composed(true);
        init.set_cancelable(true);
        init.set_clipboard_data(Some(&data));
        let event = web_sys::ClipboardEvent::new_with_event_init_dict(name, &init);
        // A browser sends it to the element the selection starts in.
        let field: &web_sys::EventTarget = &self.field(0);
        field.dispatch_event(&event.expect("event")).expect("dispatch");
        data.get_data("text/plain").expect("text")
    }

    fn heard(&mut self) -> Vec<Heard> {
        let mut events = EventBatchBuf::new();
        self.web.drain_events(&mut events);
        let events = events.as_validated();
        let at = |p: TextPlace| {
            let ix = self.fields.iter().position(|&f| f == p.field);
            (ix.expect("a field of the page"), p.offset)
        };
        let mut out = Vec::new();
        for ev in events.iter() {
            if let Some(c) = RegionCommand::of(&ev) {
                assert_eq!(ev.node(), self.region);
                let (from, to) = (at(c.range.anchor), at(c.range.focus));
                out.push(Command(c.command, from, to, c.text.to_owned()));
                if !c.html.is_empty() {
                    out.push(Html(c.html.to_owned()));
                }
            } else if let Some(s) = RegionSelection::of(&ev) {
                out.push(Moved(at(s.anchor), at(s.focus)));
            } else if text_input_event(&ev) == Some(TextInputEvent::Change) {
                let ix = self.fields.iter().position(|&f| f == ev.node());
                out.push(Change(ix.expect("field"), ev.text().to_owned()));
            }
        }
        out
    }

    fn asked(&mut self) -> Vec<Heard> {
        let mut heard = self.heard();
        heard.retain(|h| !matches!(h, Moved(..)));
        heard
    }
}

/// Waits until the browser has said where the selection is.
async fn settle() {
    let wait = js_sys::Promise::new(&mut |done, _| {
        let window = web_sys::window().expect("window");
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, 30);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(wait).await;
}

fn command(c: TextCommand, from: (usize, u32), to: (usize, u32), text: &str) -> Vec<Heard> {
    vec![Command(c, from, to, text.to_owned())]
}

#[wasm_bindgen_test]
fn the_region_takes_the_input_and_bullets_are_no_text() {
    let page = Page::new(&["one", "two"]);
    let editable = page.host.query_selector_all("[contenteditable='true']");
    assert_eq!(editable.expect("query").length(), 1);
    let sealed = page.host.query_selector_all("[contenteditable='false']");
    let sealed = sealed.expect("query");
    assert_eq!(sealed.length(), 2);
    assert_eq!(sealed.item(0).expect("bullet").text_content().as_deref(), Some("•"));
    assert!(!page.field(0).has_attribute("aria-multiline"));
    assert_eq!(page.element().get_attribute("aria-multiline").as_deref(), Some("true"));
    assert_eq!(document().active_element(), Some(page.element().into()));
}

#[wasm_bindgen_test]
fn blocks_that_come_later_are_like_the_first() {
    let mut page = Page::new(&["one"]);
    page.add("two", |_, _| {});
    let sealed = page.host.query_selector_all("[contenteditable='false']");
    assert_eq!(sealed.expect("query").length(), 2);
    page.select((0, 1), (1, 1));
    assert!(page.input("deleteContentBackward", None));
    assert_eq!(page.asked(), command(TextCommand::Delete, (0, 1), (1, 1), ""));
}

#[wasm_bindgen_test]
fn what_stays_in_one_field_is_a_change_of_that_field() {
    let mut page = Page::new(&["one", "two"]);
    page.select((1, 3), (1, 3));
    assert!(page.input("insertText", Some("ü")));
    assert!(page.input("insertLineBreak", None));
    page.select((1, 0), (1, 1));
    assert!(page.input("deleteContentBackward", None));
    assert_eq!(page.shown(), ["one", "woü\n"]);
    let changes = ["twoü", "twoü\n", "woü\n"].map(|t| Change(1, t.to_owned()));
    assert_eq!(page.asked(), changes);
}

#[wasm_bindgen_test]
fn a_range_over_several_fields_is_for_the_app() {
    let mut page = Page::new(&["one", "two", "three"]);
    for (anchor, focus) in [((0, 1), (2, 2)), ((2, 2), (0, 1))] {
        page.select(anchor, focus);
        assert!(page.input("deleteContentBackward", None));
        assert_eq!(page.asked(), command(TextCommand::Delete, (0, 1), (2, 2), ""));
        assert!(page.input("insertText", Some("X")));
        assert_eq!(page.asked(), command(TextCommand::Insert, (0, 1), (2, 2), "X"));
        assert_eq!(page.shown(), ["one", "two", "three"], "the app answers");
    }
}

#[wasm_bindgen_test]
fn enter_and_the_edges_of_a_field_are_for_the_app() {
    let mut page = Page::new(&["one", "", "three"]);
    page.select((0, 2), (0, 2));
    assert!(page.input("insertParagraph", None));
    assert_eq!(page.asked(), command(TextCommand::Insert, (0, 2), (0, 2), "\n"));
    // A keyboard on Android sends the word and Enter in one.
    page.select((0, 0), (0, 3));
    assert!(page.input("insertText", Some("One\n")));
    assert_eq!(page.asked(), command(TextCommand::Insert, (0, 0), (0, 3), "One\n"));
    for (at, kind, from, to) in [
        ((2, 0), "deleteContentBackward", (1, 0), (2, 0)),
        ((1, 0), "deleteWordBackward", (0, 3), (1, 0)),
        ((0, 0), "deleteContentBackward", (0, 0), (0, 0)),
        ((0, 3), "deleteContentForward", (0, 3), (1, 0)),
        ((1, 0), "deleteContentForward", (1, 0), (2, 0)),
        ((2, 5), "deleteContentForward", (2, 5), (2, 5)),
    ] {
        page.select(at, at);
        assert!(page.input(kind, None));
        assert_eq!(page.asked(), command(TextCommand::Delete, from, to, ""), "{kind} {at:?}");
    }
}

/// Chrome on Android merges two blocks after the event was canceled, before or after the app answers.
#[wasm_bindgen_test]
fn blocks_the_browser_merges_anyway_are_put_back() {
    for app_first in [false, true] {
        let mut page = Page::new(&["one", "two", "three"]);
        page.select((1, 0), (1, 0));
        assert!(page.input("deleteContentBackward", None));
        assert_eq!(page.asked(), command(TextCommand::Delete, (0, 3), (1, 0), ""));
        let merge = |page: &Page| {
            let (from, to) = (page.field(1), page.field(0));
            let text: web_sys::Text = page.place((0, 3)).0.unchecked_into();
            text.append_data(&from.text_content().unwrap_or_default()).expect("append");
            let row = from.parent_element().expect("row");
            row.parent_node().expect("region").remove_child(&row).expect("remove");
            to.class_list().add_1("touched").expect("class");
        };
        if !app_first {
            merge(&page);
        }
        let (first, gone) = (page.fields[0], page.rows.remove(1));
        page.fields.remove(1);
        page.commit(|tx| {
            tx.edit::<TextInput>(first).value("onetwo");
            tx.remove(gone);
        });
        if app_first {
            merge(&page);
        }
        let init = web_sys::InputEventInit::new();
        init.set_bubbles(true);
        init.set_input_type("deleteContentBackward");
        page.fire(&web_sys::InputEvent::new_with_event_init_dict("input", &init).expect("event"));
        assert_eq!(page.shown(), ["onetwo", "three"], "app first: {app_first}");
        assert_eq!(page.asked(), []);
    }
}

/// The app has answered, so Chrome finds nothing to delete; it moves the caret all the same.
#[wasm_bindgen_test]
async fn the_caret_stands_where_the_app_wants_it_after_a_join() {
    let mut page = Page::new(&["one", "two"]);
    page.select((1, 0), (1, 0));
    assert!(page.input("deleteContentBackward", None));
    assert_eq!(page.asked(), command(TextCommand::Delete, (0, 3), (1, 0), ""));
    let (region, first, gone) = (page.region, page.fields[0], page.rows.remove(1));
    page.fields.remove(1);
    page.commit(|tx| {
        tx.edit::<TextInput>(first).value("onetwo");
        tx.remove(gone);
        tx.edit::<TextRegion>(region)
            .anchor_field(first.raw())
            .anchor_offset(3)
            .focus_field(first.raw())
            .focus_offset(3)
            .selection_gen(1);
    });
    let init = web_sys::InputEventInit::new();
    init.set_bubbles(true);
    init.set_input_type("deleteContentBackward");
    page.fire(&web_sys::InputEvent::new_with_event_init_dict("input", &init).expect("event"));
    page.select((0, 5), (0, 5));
    settle().await;
    assert_eq!(selection().focus_offset(), 3);
    assert_eq!(page.heard(), [], "nothing moved for the app");
}

#[wasm_bindgen_test]
fn copy_cut_and_paste_go_over_fields() {
    let mut page = Page::new(&["one", "two", "three"]);
    page.select((2, 2), (0, 1));
    assert_eq!(page.clip("copy"), "ne\ntwo\nth");
    assert_eq!(page.asked(), command(TextCommand::Copy, (0, 1), (2, 2), "ne\ntwo\nth"));
    assert_eq!(page.clip("cut"), "ne\ntwo\nth");
    assert_eq!(page.asked(), command(TextCommand::Cut, (0, 1), (2, 2), "ne\ntwo\nth"));
    assert_eq!(page.shown(), ["one", "two", "three"], "the app answers");
    page.select((1, 1), (1, 1));
    assert_eq!(page.clip("copy"), "", "nothing is selected");
    assert_eq!(page.asked(), []);
    let data = web_sys::DataTransfer::new().expect("data");
    data.set_data("text/plain", "a\nb").expect("plain");
    data.set_data("text/html", "<p>a<p>b").expect("html");
    assert!(page.input_with("insertFromPaste", |init| init.set_data_transfer(Some(&data))));
    let pasted = Command(TextCommand::Paste, (1, 1), (1, 1), "a\nb".to_owned());
    assert_eq!(page.asked(), [pasted, Html("<p>a<p>b".to_owned())]);
}

#[wasm_bindgen_test]
fn undo_is_for_the_app_and_a_menu_undoes_one_step() {
    let mut page = Page::new(&["one", "two"]);
    page.select((1, 1), (1, 1));
    assert!(page.input("insertText", Some("X")));
    page.asked();
    assert!(page.undo_key(false) && page.undo_key(true));
    let asked = page.asked();
    assert_eq!(asked[..1], command(TextCommand::Undo, (1, 2), (1, 2), ""));
    assert_eq!(asked[1..], command(TextCommand::Redo, (1, 2), (1, 2), ""));
    for _ in 0..3 {
        assert!(page.input("historyUndo", None));
    }
    assert_eq!(page.asked(), command(TextCommand::Undo, (1, 2), (1, 2), ""));
    assert_eq!(page.shown(), ["one", "tXwo"]);
}

/// The browser would merge the elements it composes over.
#[wasm_bindgen_test]
fn a_composition_over_several_fields_starts_in_the_first() {
    let mut page = Page::new(&["one", "two", "three"]);
    page.select((2, 2), (0, 1));
    page.compose("compositionstart", "");
    assert_eq!(page.asked(), command(TextCommand::Delete, (0, 1), (2, 2), ""));
    assert!(selection().is_collapsed());
    // The app answers while the browser composes, and the text stays where it is written.
    let (node, at) = page.place((0, 1));
    let text: web_sys::Text = node.unchecked_into();
    text.insert_data(at, "に").expect("insert");
    selection().collapse_with_offset(Some(&text), at + 1).expect("caret");
    page.compose("compositionupdate", "に");
    let (first, gone) = (page.fields[0], page.rows.split_off(1));
    let region = page.region;
    page.commit(|tx| {
        tx.edit::<TextInput>(first).value("oree");
        tx.edit::<TextRegion>(region)
            .anchor_field(first.raw())
            .focus_field(first.raw())
            .selection_gen(1);
        for row in gone {
            tx.remove(row);
        }
    });
    assert_eq!(page.shown(), ["oにne"]);
    assert_eq!(selection().focus_offset(), at + 1, "the caret is the user's");
    page.compose("compositionend", "に");
    let shown = page.shown();
    assert_eq!(shown.len(), 1);
    assert!(shown[0].contains('に') && shown[0].ends_with("ree"), "{shown:?}");
    assert_eq!(page.asked(), [Change(0, shown[0].clone())]);
}

#[wasm_bindgen_test]
async fn the_app_hears_where_the_selection_is_and_can_ask_for_one() {
    let mut page = Page::new(&["one", "two"]);
    page.select((1, 2), (0, 1));
    settle().await;
    assert_eq!(page.heard(), [Moved((1, 2), (0, 1))]);
    // Enter: a new field and the caret in it, in one commit.
    let region = page.region;
    page.add("new", |tx, field| {
        tx.edit::<TextRegion>(region)
            .anchor_field(field.raw())
            .anchor_offset(1)
            .focus_field(field.raw())
            .focus_offset(99)
            .selection_gen(1);
    });
    settle().await;
    assert_eq!(page.heard(), [], "the app knows what it asked for");
    assert!(page.input("insertText", Some("X")));
    assert_eq!(page.asked(), [Change(2, "nX".to_owned())]);
}

#[wasm_bindgen_test]
fn select_all_takes_every_text_and_no_bullet() {
    let page = Page::new(&["one", "two", "three"]);
    page.select((1, 1), (1, 1));
    js_sys::Function::new_no_args("document.execCommand('selectAll')")
        .call0(&wasm_bindgen::JsValue::NULL)
        .expect("select all");
    assert_eq!(page.clip("copy"), "one\ntwo\nthree");
    assert!(!String::from(selection().to_string()).contains('•'));
}

#[wasm_bindgen_test]
async fn three_clicks_select_one_field() {
    let mut page = Page::new(&["one", "two", "three"]);
    for (clicks, end) in [(1, (1, 0)), (3, (0, 3))] {
        // As Chrome selects it.
        page.select((0, 0), (1, 0));
        let init = web_sys::MouseEventInit::new();
        init.set_bubbles(true);
        init.set_detail(clicks);
        let event = web_sys::MouseEvent::new_with_mouse_event_init_dict("mouseup", &init);
        page.fire(&event.expect("event"));
        settle().await;
        assert_eq!(page.heard(), [Moved((0, 0), end)]);
        assert!(page.input("insertText", Some("X")));
        let asked = page.asked();
        if clicks == 1 {
            assert_eq!(asked, command(TextCommand::Insert, (0, 0), end, "X"));
        } else {
            assert_eq!(asked, [Change(0, "X".to_owned())]);
        }
    }
}

#[wasm_bindgen_test]
fn places_outside_the_text_count_as_the_nearest_ones() {
    let mut page = Page::new(&["one", "two", "three"]);
    let region: Node = page.element().into();
    let bullet = page.field(1).previous_sibling().expect("bullet");
    let s = selection();
    // Everything, as Firefox selects it.
    s.set_base_and_extent(&region, 0, &region, 3).expect("all");
    assert_eq!(page.clip("copy"), "one\ntwo\nthree");
    page.asked();
    // From behind a bullet to before the last row.
    s.set_base_and_extent(&bullet, 0, &region, 2).expect("middle");
    assert_eq!(page.clip("copy"), "two");
    assert_eq!(page.asked(), command(TextCommand::Copy, (1, 0), (1, 3), "two"));
}

#[wasm_bindgen_test]
fn a_region_to_read_can_be_copied_and_not_changed() {
    let mut page = Page::new(&["one", "two"]);
    let region = page.region;
    page.commit(|tx| {
        tx.edit::<TextRegion>(region).read_only(true);
    });
    assert_eq!(page.element().get_attribute("aria-readonly").as_deref(), Some("true"));
    page.select((0, 1), (1, 1));
    assert_eq!(page.clip("cut"), "ne\nt");
    assert_eq!(page.asked(), command(TextCommand::Copy, (0, 1), (1, 1), "ne\nt"));
    page.select((0, 1), (0, 1));
    assert!(page.input("insertText", Some("X")) && page.input("insertParagraph", None));
    assert!(page.undo_key(false));
    assert_eq!(page.asked(), []);
    assert_eq!(page.shown(), ["one", "two"]);
}

/// Spelling helpers and translators write into the page as they like. In a region they do it in
/// several fields at once, and put elements of their own between the blocks.
#[wasm_bindgen_test]
async fn what_others_write_in_a_region_is_heard_and_nothing_else_stays() {
    let mut page = Page::new(&["one", "two", "three", "four"]);
    let mut seed = 11_u32;
    let mut random = move |below: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % below
    };
    let mut known = page.shown();
    let own = |name: &str| document().create_element(name).expect("element");
    for round in 0..80 {
        let mut did = Vec::new();
        for _ in 0..=random(2) {
            let ix = random(4) as usize;
            let kind = random(6);
            did.push((kind, ix));
            let field = page.field(ix);
            let run = field.first_child();
            match (kind, run) {
                (0, Some(run)) => run.set_text_content(Some("spelled")),
                (1, Some(run)) => {
                    let font = own("font");
                    field.replace_child(&font, &run).expect("replace");
                    font.append_child(&run).expect("wrap");
                }
                (2, _) => field.set_inner_html("<b>trans</b><i>lated</i>"),
                (3, _) => {
                    let el = own("x-helper");
                    el.set_attribute("contenteditable", "false").expect("attribute");
                    let row = field.parent_element().expect("row");
                    row.insert_before(&el, Some(&field)).expect("insert");
                }
                (4, _) => drop(page.element().prepend_with_node_1(&own("x-helper"))),
                _ => field.set_attribute("data-helper", "1").expect("attribute"),
            }
        }
        let written = page.shown();
        settle().await;
        for heard in page.asked() {
            match heard {
                Change(ix, text) => {
                    // An app writes back what it hears.
                    let field = page.fields[ix];
                    page.commit(|tx| {
                        tx.edit::<TextInput>(field).value(&text);
                    });
                    known[ix] = text;
                }
                other => panic!("round {round} {did:?}: {other:?}"),
            }
        }
        assert_eq!(page.shown(), written, "round {round} {did:?}: text was lost");
        assert_eq!(known, written, "round {round} {did:?}: the app does not know it");
        for ix in 0..4 {
            let html = page.field(ix).inner_html();
            let is_own = !["<font", "<b>", "<i>"].iter().any(|tag| html.contains(tag));
            assert!(is_own, "round {round} {did:?}: {html}");
        }
        // The app goes on: with other text, and with the order of the blocks.
        if random(4) == 0 {
            let ix = random(4) as usize;
            let (field, region) = (page.fields[ix], page.region);
            page.rows.swap(ix, 0);
            page.fields.swap(ix, 0);
            let rows = page.rows.clone();
            page.commit(|tx| {
                tx.edit::<TextInput>(field).value("app");
                tx.set_children(region, &rows);
            });
            known.swap(ix, 0);
            known[0] = "app".to_owned();
            assert_eq!(page.shown(), known, "round {round}: after the app wrote");
        }
    }
}
