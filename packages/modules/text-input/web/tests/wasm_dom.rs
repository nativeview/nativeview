//! Real headless-Chrome `wasm32` tests for `TextInputWebSystem` live DOM selection sync:
//! programmatic `.value` writes re-baselining echo suppression, WebKit-style document-target
//! `selectionchange`, IME-deferred `selection_gen` replay on `compositionend` / `focusout`
//! cancel vs consume on commit, selection restore across `<input>` -> `<textarea>` retags, a
//! composition on one input leaving sibling inputs' `selection_gen` live, and surfaces mounted
//! inside a `ShadowRoot` (document `selectionchange` resolved through the shadow tree).
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-text-input-web --target wasm32-unknown-unknown --test wasm_dom`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::EventBatchBuf;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{register_core_tables, Layout};
use nativeview_text_input::{
    text_input_event, text_input_selection, TextInput, TextInputEvent, TextSelection,
};
use nativeview_text_input_web::TextInputWebSystem;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct Dom {
    /// Element appended to `<body>` (the shadow host when mounted into a `ShadowRoot`).
    host: web_sys::Element,
    /// Surface mount root the backend renders into.
    mount: web_sys::Element,
    store: NodeStore,
    web: WebBackend,
    sys: TextInputWebSystem,
    inp: NodeId,
    /// Every controlled input, in document order (`inp` first).
    nodes: Vec<NodeId>,
}

impl Dom {
    fn mount(id: &str, value: &str) -> Self {
        Self::mount_with(id, &[value], false)
    }

    /// Mounts one controlled `<input>` per `values` entry, inside an open `ShadowRoot` when
    /// `shadow`.
    fn mount_with(id: &str, values: &[&str], shadow: bool) -> Self {
        register_core_tables();
        let doc = document();
        if let Some(old) = doc.get_element_by_id(id) {
            old.remove();
        }
        let host = doc.create_element("div").expect("browser DOM");
        host.set_id(id);
        doc.body().expect("browser DOM").append_child(&host).expect("browser DOM");
        let mount = if shadow {
            let shadow_root = host
                .attach_shadow(&web_sys::ShadowRootInit::new(web_sys::ShadowRootMode::Open))
                .expect("browser DOM");
            let mount = doc.create_element("div").expect("browser DOM");
            shadow_root.append_child(&mount).expect("browser DOM");
            mount
        } else {
            host.clone()
        };
        let sys = TextInputWebSystem::new();
        let mut web = WebBackend::mount_into(mount.clone());
        web.register_table_system(sys.clone());
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let nodes: Vec<NodeId> = values.iter().map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &nodes);
        for (&node, value) in nodes.iter().zip(values) {
            tx.edit::<TextInput>(node)
                .value(value)
                .listen(TextInputEvent::Change)
                .listen(TextInputEvent::SelectionChange)
                .listen(TextInputEvent::CompositionEnd);
        }
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("browser DOM");
        Self { host, mount, store, web, sys, inp: nodes[0], nodes }
    }

    fn edit(&mut self, f: impl for<'a> FnOnce(<TextInput as NvTable>::Mut<'a>)) {
        self.edit_node(self.inp, f);
    }

    fn edit_node(&mut self, node: NodeId, f: impl for<'a> FnOnce(<TextInput as NvTable>::Mut<'a>)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(tx.edit::<TextInput>(node));
        tx.commit_into(&mut changes);
        self.web.commit(&self.store, &changes).expect("browser DOM");
    }

    fn request(&mut self, sel: TextSelection, selection_gen: u32) {
        self.request_on(self.inp, sel, selection_gen);
    }

    fn request_on(&mut self, node: NodeId, sel: TextSelection, selection_gen: u32) {
        self.edit_node(node, |e| {
            e.selection_start(sel.anchor)
                .selection_end(sel.focus)
                .selection_gen(selection_gen);
        });
    }

    fn el(&self) -> web_sys::Element {
        self.el_at(0)
    }

    /// The `i`-th mounted control (document order).
    fn el_at(&self, i: u32) -> web_sys::Element {
        self.mount
            .query_selector_all("input,textarea")
            .expect("browser DOM")
            .item(i)
            .expect("mounted control")
            .dyn_into()
            .expect("element")
    }

    fn input(&self) -> web_sys::HtmlInputElement {
        self.el().dyn_into().expect("<input>")
    }

    fn input_at(&self, i: u32) -> web_sys::HtmlInputElement {
        self.el_at(i).dyn_into().expect("<input>")
    }

    fn dom_range(&self) -> (u32, u32) {
        dom_range_of(&self.el())
    }

    fn fire(&self, target: &web_sys::EventTarget, name: &str) {
        let init = web_sys::EventInit::new();
        init.set_bubbles(true);
        init.set_composed(true);
        let ev = web_sys::Event::new_with_event_init_dict(name, &init).expect("browser DOM");
        target.dispatch_event(&ev).expect("browser DOM");
    }

    fn compose(&self, name: &str, data: &str) {
        self.compose_on(&self.el(), name, data);
    }

    fn compose_on(&self, target: &web_sys::Element, name: &str, data: &str) {
        let init = web_sys::CompositionEventInit::new();
        init.set_bubbles(true);
        init.set_composed(true);
        init.set_data(data);
        let ev = web_sys::CompositionEvent::new_with_event_init_dict(name, &init).expect("browser DOM");
        target.dispatch_event(&ev).expect("browser DOM");
    }

    fn drain(&mut self) -> Vec<(TextInputEvent, String, Option<TextSelection>)> {
        self.drain_of(self.inp)
    }

    fn drain_of(&mut self, node: NodeId) -> Vec<(TextInputEvent, String, Option<TextSelection>)> {
        let mut buf = EventBatchBuf::new();
        self.web.drain_events(&mut buf);
        buf.as_validated()
            .iter()
            .filter(|ev| ev.node() == node)
            .filter_map(|ev| {
                Some((text_input_event(&ev)?, ev.text().to_owned(), text_input_selection(&ev)))
            })
            .collect()
    }

    fn selection_events(&mut self) -> Vec<TextSelection> {
        self.selection_events_of(self.inp)
    }

    fn selection_events_of(&mut self, node: NodeId) -> Vec<TextSelection> {
        self.drain_of(node)
            .into_iter()
            .filter(|(k, _, _)| *k == TextInputEvent::SelectionChange)
            .filter_map(|(_, _, s)| s)
            .collect()
    }
}

fn dom_range_of(el: &web_sys::Element) -> (u32, u32) {
    if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        (i.selection_start().expect("browser DOM").expect("browser DOM"), i.selection_end().expect("browser DOM").expect("browser DOM"))
    } else {
        let t = el.dyn_ref::<web_sys::HtmlTextAreaElement>().expect("browser DOM");
        (t.selection_start().expect("browser DOM").expect("browser DOM"), t.selection_end().expect("browser DOM").expect("browser DOM"))
    }
}

impl Drop for Dom {
    fn drop(&mut self) {
        self.host.remove();
    }
}

fn document() -> web_sys::Document {
    web_sys::window().expect("browser DOM").document().expect("browser DOM")
}

#[wasm_bindgen_test]
fn programmatic_value_write_rebaselines_selection_echo() {
    let mut d = Dom::mount("nv-ti-rebaseline", "hello");
    let inp = d.input();
    inp.focus().expect("browser DOM");
    inp.set_selection_range(2, 2).expect("browser DOM");
    d.fire(&inp, "keyup");
    assert_eq!(d.selection_events(), vec![TextSelection::collapsed(2)]);

    // Controlled value rewrite without a selection request: the browser moves the caret to the
    // end, which must become the echo baseline.
    d.edit(|e| {
        e.value("hello world");
    });
    assert_eq!(d.dom_range(), (11, 11));
    assert_eq!(
        d.sys.lock_sync_tracker().last_selection(d.inp),
        Some(TextSelection::collapsed(11))
    );
    // The user clicking back to the previous offset is a real change, not an echo.
    inp.set_selection_range(2, 2).expect("browser DOM");
    d.fire(&inp, "mouseup");
    assert_eq!(d.selection_events(), vec![TextSelection::collapsed(2)]);
}

#[wasm_bindgen_test]
fn document_target_selectionchange_resolves_focused_control() {
    let mut d = Dom::mount("nv-ti-doc-selchange", "a🚀b");
    let inp = d.input();
    inp.focus().expect("browser DOM");
    // UTF-16 [1, 3) covers the emoji; reported as UTF-8 bytes [1, 5).
    inp.set_selection_range(1, 3).expect("browser DOM");
    d.fire(&document(), "selectionchange");
    assert_eq!(d.selection_events(), vec![TextSelection::new(1, 5)]);
    d.fire(&document(), "selectionchange");
    assert!(d.selection_events().is_empty(), "unchanged selection is deduplicated");

    // Unfocused: a document selectionchange is never attributed to the control.
    inp.blur().expect("browser DOM");
    inp.set_selection_range(0, 1).expect("browser DOM");
    d.fire(&document(), "selectionchange");
    assert!(d.selection_events().is_empty());
}

#[wasm_bindgen_test]
fn cancelled_composition_replays_deferred_selection_into_dom() {
    let mut d = Dom::mount("nv-ti-ime-cancel", "hello");
    let inp = d.input();
    inp.focus().expect("browser DOM");
    inp.set_selection_range(5, 5).expect("browser DOM");
    d.compose("compositionstart", "");
    d.request(TextSelection::new(1, 3), 1);
    assert_eq!(d.dom_range(), (5, 5), "no DOM selection write under an active preedit");
    d.drain();

    d.compose("compositionend", "");
    assert_eq!(d.dom_range(), (1, 3));
    assert_eq!(
        d.drain(),
        vec![(TextInputEvent::CompositionEnd, String::new(), None)]
    );
    assert_eq!(d.sys.lock_sync_tracker().applied_selection_gen(d.inp), 1);
}

#[wasm_bindgen_test]
fn committed_composition_consumes_deferred_selection() {
    let mut d = Dom::mount("nv-ti-ime-commit", "ab");
    let inp = d.input();
    inp.focus().expect("browser DOM");
    d.compose("compositionstart", "");
    d.request(TextSelection::new(0, 1), 2);
    inp.set_value("ab日本");
    inp.set_selection_range(4, 4).expect("browser DOM");
    d.drain();

    d.compose("compositionend", "日本");
    assert_eq!(d.dom_range(), (4, 4), "the user's committed caret stays");
    let end = TextSelection::collapsed("ab日本".len() as u32);
    assert_eq!(
        d.drain(),
        vec![
            (TextInputEvent::CompositionEnd, "日本".into(), None),
            (TextInputEvent::Change, "ab日本".into(), Some(end)),
        ]
    );
    assert_eq!(d.sys.lock_sync_tracker().applied_selection_gen(d.inp), 2);
    d.edit(|e| {
        e.value("ab日本");
    });
    assert_eq!(d.dom_range(), (4, 4), "the consumed gen never replays");
}

#[wasm_bindgen_test]
fn focusout_during_composition_replays_deferred_selection() {
    let mut d = Dom::mount("nv-ti-ime-blur", "hello");
    let inp = d.input();
    inp.focus().expect("browser DOM");
    inp.set_selection_range(5, 5).expect("browser DOM");
    d.compose("compositionstart", "");
    d.request(TextSelection::new(0, 2), 3);
    assert_eq!(d.dom_range(), (5, 5));
    inp.blur().expect("browser DOM");
    assert!(!d.sys.ime_guard().is_composing());
    assert_eq!(d.dom_range(), (0, 2));
    assert_eq!(d.sys.lock_sync_tracker().applied_selection_gen(d.inp), 3);
}

#[wasm_bindgen_test]
fn retag_to_textarea_restores_selection() {
    let mut d = Dom::mount("nv-ti-retag", "hello world");
    let inp = d.input();
    inp.focus().expect("browser DOM");
    inp.set_selection_range(2, 5).expect("browser DOM");
    d.fire(&inp, "select");
    assert_eq!(d.selection_events(), vec![TextSelection::new(2, 5)]);

    d.edit(|e| {
        e.multiline(true);
    });
    let el = d.el();
    assert!(el.tag_name().eq_ignore_ascii_case("textarea"));
    assert_eq!(d.dom_range(), (2, 5));
}

#[wasm_bindgen_test]
fn selection_gen_one_zero_one_writes_dom_again() {
    let mut d = Dom::mount("nv-ti-gen-rearm", "hello world");
    let inp = d.input();
    inp.focus().expect("browser DOM");
    d.request(TextSelection::new(0, 5), 1);
    assert_eq!(d.dom_range(), (0, 5));
    inp.set_selection_range(11, 11).expect("browser DOM");
    d.request(TextSelection::default(), 0);
    assert_eq!(d.dom_range(), (11, 11));
    d.request(TextSelection::new(6, 11), 1);
    assert_eq!(d.dom_range(), (6, 11));
}

#[wasm_bindgen_test]
fn composition_on_one_input_leaves_sibling_selection_gen_live() {
    let mut d = Dom::mount_with("nv-ti-ime-sibling", &["hello", "world wide"], false);
    let (a, b) = (d.input_at(0), d.input_at(1));
    let sib = d.nodes[1];
    a.focus().expect("browser DOM");
    a.set_selection_range(5, 5).expect("browser DOM");
    d.compose_on(&a, "compositionstart", "");

    // The sibling is not composing: its request lands in the DOM at once and is never parked.
    d.request_on(sib, TextSelection::new(6, 10), 1);
    assert_eq!(dom_range_of(&b), (6, 10));
    let t = d.sys.lock_sync_tracker();
    assert_eq!(t.applied_selection_gen(sib), 1);
    assert_eq!(t.pending_selection(sib), None);
    drop(t);
    // The composing input still defers its own request.
    d.request(TextSelection::new(0, 1), 4);
    assert_eq!(d.dom_range(), (5, 5));

    // The sibling's own selection events still report while the other input composes.
    d.drain_of(sib);
    b.set_selection_range(0, 5).expect("browser DOM");
    d.fire(&b, "select");
    assert_eq!(d.selection_events_of(sib), vec![TextSelection::new(0, 5)]);
    // The composing input's selection events stay suppressed.
    a.set_selection_range(1, 1).expect("browser DOM");
    d.fire(&a, "keyup");
    assert!(d.selection_events().is_empty());

    // Ending the composition replays only the composing input's request; the sibling is untouched.
    d.compose_on(&a, "compositionend", "");
    assert!(!d.sys.ime_guard().is_composing());
    assert_eq!(d.dom_range(), (0, 1));
    assert_eq!(dom_range_of(&b), (0, 5));
    assert_eq!(d.sys.lock_sync_tracker().applied_selection_gen(d.inp), 4);
}

#[wasm_bindgen_test]
fn shadow_root_surface_resolves_focused_control_and_ime_defer() {
    let mut d = Dom::mount_with("nv-ti-shadow", &["a🚀b", "xyz"], true);
    let root = d.host.shadow_root().expect("open shadow root");
    let (a, b) = (d.input_at(0), d.input_at(1));
    let sib = d.nodes[1];
    a.focus().expect("browser DOM");
    // The document sees the shadow host focused; the control is only visible through the shadow
    // root's `activeElement`.
    assert_eq!(document().active_element().as_ref(), Some(&d.host));
    assert_eq!(root.active_element().as_ref(), Some(a.unchecked_ref::<web_sys::Element>()));

    // Document-target `selectionchange` resolves the focused control inside the shadow tree.
    a.set_selection_range(1, 3).expect("browser DOM");
    d.fire(&document(), "selectionchange");
    assert_eq!(d.selection_events(), vec![TextSelection::new(1, 5)]);

    // Focus moves to the sibling inside the same shadow tree: attributed to the sibling only.
    b.focus().expect("browser DOM");
    b.set_selection_range(0, 2).expect("browser DOM");
    d.fire(&document(), "selectionchange");
    let mut buf = EventBatchBuf::new();
    d.web.drain_events(&mut buf);
    let sel: Vec<_> = buf
        .as_validated()
        .iter()
        .filter(|ev| text_input_event(ev) == Some(TextInputEvent::SelectionChange))
        .map(|ev| (ev.node(), text_input_selection(&ev)))
        .collect();
    assert_eq!(sel, vec![(sib, Some(TextSelection::new(0, 2)))]);

    // Composing inside the shadow tree defers the composing control's request and suppresses its
    // document `selectionchange`; the composed `compositionend` replays it.
    a.focus().expect("browser DOM");
    a.set_selection_range(3, 3).expect("browser DOM");
    d.fire(&document(), "selectionchange");
    d.drain();
    d.compose_on(&a, "compositionstart", "");
    assert!(d.sys.ime_guard().is_composing_node(d.inp));
    d.request(TextSelection::new(0, 1), 2);
    assert_eq!(d.dom_range(), (3, 3));
    a.set_selection_range(0, 0).expect("browser DOM");
    d.fire(&document(), "selectionchange");
    assert!(d.selection_events().is_empty(), "no selection events while composing");
    d.compose_on(&a, "compositionend", "");
    assert_eq!(d.dom_range(), (0, 1));
    assert_eq!(
        d.drain(),
        vec![(TextInputEvent::CompositionEnd, String::new(), None)]
    );
}

/// A browser forgets how far a field was scrolled when it leaves the document.
#[wasm_bindgen_test]
fn a_field_with_many_lines_that_moves_to_another_parent_stays_where_it_was_scrolled() {
    let mut dom = Dom::mount("nv-text-input-moves", "");
    let node = dom.inp;
    {
        let mut changes = ChangeSet::default();
        let mut tx = dom.store.tx();
        tx.edit::<TextInput>(node).multiline(true).value(&"line\n".repeat(80));
        tx.edit::<Layout>(node).width(Length::points(120.0)).height(Length::points(60.0));
        tx.commit_into(&mut changes);
        dom.web.commit(&dom.store, &changes).expect("browser DOM");
    }
    let field = || document().get_element_by_id("nv-text-input-moves").expect("mount").query_selector("textarea").expect("query").expect("textarea");
    field().set_scroll_top(200);
    assert_eq!(field().scroll_top(), 200);
    let mut changes = ChangeSet::default();
    let mut tx = dom.store.tx();
    let parent = tx.create();
    tx.set_children(NodeId::ROOT, &[parent]);
    tx.set_children(parent, &[node]);
    tx.commit_into(&mut changes);
    dom.web.commit(&dom.store, &changes).expect("browser DOM");
    assert_eq!(field().scroll_top(), 200, "direct move keeps textarea scroll");
    // Moving a wrapper subtree containing the textarea also keeps its scroll offset.
    let mut changes = ChangeSet::default();
    let mut tx = dom.store.tx();
    let outer = tx.create();
    tx.set_children(NodeId::ROOT, &[outer]);
    tx.set_children(outer, &[parent]);
    tx.commit_into(&mut changes);
    dom.web.commit(&dom.store, &changes).expect("browser DOM");
    assert_eq!(field().scroll_top(), 200, "ancestor move keeps descendant textarea scroll");
}
