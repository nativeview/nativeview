//! A page with one field with formatted text, for tests in a real browser.

use nativeview_abi::EventBatchBuf;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{Interaction, Layout, Typography, register_core_tables};
use nativeview_text_input::{
    TextInput, TextInputEvent, TextInputSpan, TextInputSpans, text_input_event,
    text_input_selection,
};
use nativeview_text_input_web::TextInputWebSystem;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, InputEvent, InputEventInit, Node};

pub struct Page {
    pub host: Element,
    pub store: NodeStore,
    pub web: WebBackend,
    pub node: NodeId,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.host.remove();
    }
}

pub type Reports = Vec<(TextInputEvent, String, Option<(u32, u32)>)>;

pub fn document() -> web_sys::Document {
    web_sys::window()
        .expect("window")
        .document()
        .expect("document")
}

pub fn bold(start: u32, end: u32) -> TextInputSpans {
    TextInputSpans::from_spans([TextInputSpan::new(start, end).with_font_weight(700)])
}

impl Page {
    pub fn new(value: &str, spans: &TextInputSpans) -> Self {
        Self::with(value, spans, |edit| {
            edit.multiline(true);
        })
    }

    pub fn with(
        value: &str,
        spans: &TextInputSpans,
        more: impl for<'a> FnOnce(<TextInput as NvTable>::Mut<'a>),
    ) -> Self {
        register_core_tables();
        let host = document().create_element("div").expect("div");
        document()
            .body()
            .expect("body")
            .append_child(&host)
            .expect("append");
        let mut web = WebBackend::mount_into(host.clone());
        web.register_table_system(TextInputWebSystem::new());
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node).width(Length::points(260.0));
        tx.edit::<Typography>(node).font_size(16.0);
        tx.edit::<Interaction>(node).focusable(true);
        let edit = tx
            .edit::<TextInput>(node)
            .rich(true)
            .value(value)
            .spans(Some(spans));
        more(
            edit.listen(TextInputEvent::Change)
                .listen(TextInputEvent::SelectionChange)
                .listen(TextInputEvent::Submit)
                .listen(TextInputEvent::CompositionEnd),
        );
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("commit");
        Self {
            host,
            store,
            web,
            node,
        }
    }

    pub fn edit(&mut self, f: impl for<'a> FnOnce(<TextInput as NvTable>::Mut<'a>)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(tx.edit::<TextInput>(self.node));
        tx.commit_into(&mut changes);
        self.web.commit(&self.store, &changes).expect("commit");
    }

    pub fn field(&self) -> HtmlElement {
        let found = self.host.query_selector("[data-nv-rich]").expect("query");
        found.expect("rich field").unchecked_into()
    }

    pub fn text(&self) -> String {
        self.field().text_content().unwrap_or_default()
    }

    /// The text that is drawn bold.
    pub fn bold(&self) -> String {
        let runs = self
            .field()
            .query_selector_all("[style*='700']")
            .expect("query");
        (0..runs.length())
            .filter_map(|i| runs.item(i)?.text_content())
            .collect::<Vec<_>>()
            .join("|")
    }

    /// The place before UTF-16 unit `at` of the text.
    pub fn place(&self, mut at: u32) -> (Node, u32) {
        let walker = document()
            .create_tree_walker_with_what_to_show(&self.field(), 4)
            .expect("walker");
        while let Some(node) = walker.next_node().expect("next") {
            let len = node.node_value().unwrap_or_default().encode_utf16().count() as u32;
            if at <= len {
                return (node, at);
            }
            at -= len;
        }
        (self.field().into(), 0)
    }

    pub fn select(&self, anchor: u32, focus: u32) {
        self.field().focus().expect("focus");
        let ((a, at), (f, to)) = (self.place(anchor), self.place(focus));
        selection()
            .set_base_and_extent(&a, at, &f, to)
            .expect("select");
    }

    /// `beforeinput` as a browser sends it; `true` when the field canceled it.
    pub fn input(&self, kind: &str, data: Option<&str>, range: Option<(u32, u32)>) -> bool {
        let init = InputEventInit::new();
        init.set_bubbles(true);
        init.set_composed(true);
        init.set_cancelable(true);
        init.set_input_type(kind);
        init.set_data(data);
        if let Some((start, end)) = range {
            let ((s, at), (e, to)) = (self.place(start), self.place(end));
            let range = web_sys::StaticRangeInit::new(&e, to, &s, at);
            let range = web_sys::StaticRange::new(&range).expect("range");
            init.set_target_ranges(&js_sys::Array::of1(&range));
        }
        let event = InputEvent::new_with_event_init_dict("beforeinput", &init).expect("event");
        !self.field().dispatch_event(&event).expect("dispatch")
    }

    pub fn fire(&self, event: &web_sys::Event) -> bool {
        !self.field().dispatch_event(event).expect("dispatch")
    }

    pub fn compose(&self, name: &str, data: &str) {
        let init = web_sys::CompositionEventInit::new();
        init.set_bubbles(true);
        init.set_composed(true);
        init.set_data(data);
        let event = web_sys::CompositionEvent::new_with_event_init_dict(name, &init);
        self.fire(&event.expect("event"));
    }

    pub fn key(&self, key: &str, meta: bool, shift: bool) -> bool {
        let init = web_sys::KeyboardEventInit::new();
        init.set_bubbles(true);
        init.set_composed(true);
        init.set_cancelable(true);
        init.set_key(key);
        init.set_meta_key(meta);
        init.set_shift_key(shift);
        let event = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init);
        self.fire(&event.expect("event"))
    }

    pub fn reports(&mut self) -> Reports {
        let mut events = EventBatchBuf::new();
        self.web.drain_events(&mut events);
        let events = events.as_validated();
        let reports = events.iter().filter_map(|ev| {
            let at = text_input_selection(&ev).map(|s| (s.anchor, s.focus));
            Some((text_input_event(&ev)?, ev.text().to_owned(), at))
        });
        reports.collect()
    }

    pub fn changes(&mut self) -> Vec<(String, Option<(u32, u32)>)> {
        let all = self.reports().into_iter();
        all.filter(|r| r.0 == TextInputEvent::Change)
            .map(|r| (r.1, r.2))
            .collect()
    }
}

pub fn selection() -> web_sys::Selection {
    let window = web_sys::window().expect("window");
    window
        .get_selection()
        .expect("selection")
        .expect("selection")
}

/// Lets the browser report what changed: it does so before the next promise goes on.
pub async fn tick() {
    for _ in 0..3 {
        let next = js_sys::Promise::resolve(&wasm_bindgen::JsValue::NULL);
        let _ = wasm_bindgen_futures::JsFuture::from(next).await;
    }
}
