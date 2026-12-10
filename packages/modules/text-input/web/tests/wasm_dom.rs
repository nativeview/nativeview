//! Real headless-Chrome `wasm32` tests for `TextInputWebSystem` live DOM selection sync:
//! programmatic `.value` writes re-baselining echo suppression, WebKit-style document-target
//! `selectionchange`, IME-deferred `selection_gen` replay on `compositionend` / `focusout`
//! cancel vs consume on commit, and selection restore across `<input>` -> `<textarea>` retags.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-text-input-web --target wasm32-unknown-unknown --test wasm_dom`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::EventBatchBuf;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::register_core_tables;
use nativeview_text_input::{
    text_input_event, text_input_selection, TextInput, TextInputEvent, TextSelection,
};
use nativeview_text_input_web::TextInputWebSystem;
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

struct Dom {
    container: web_sys::Element,
    store: NodeStore,
    web: WebBackend,
    sys: TextInputWebSystem,
    inp: NodeId,
}

impl Dom {
    fn mount(id: &str, value: &str) -> Self {
        register_core_tables();
        let doc = document();
        if let Some(old) = doc.get_element_by_id(id) {
            old.remove();
        }
        let container = doc.create_element("div").expect("browser DOM");
        container.set_id(id);
        doc.body().expect("browser DOM").append_child(&container).expect("browser DOM");
        let sys = TextInputWebSystem::new();
        let mut web = WebBackend::mount_into(container.clone());
        web.register_table_system(sys.clone());
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let inp = tx.create();
        tx.set_children(NodeId::ROOT, &[inp]);
        tx.edit::<TextInput>(inp)
            .value(value)
            .listen(TextInputEvent::Change)
            .listen(TextInputEvent::SelectionChange)
            .listen(TextInputEvent::CompositionEnd);
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("browser DOM");
        Self { container, store, web, sys, inp }
    }

    fn edit(&mut self, f: impl for<'a> FnOnce(<TextInput as NvTable>::Mut<'a>)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        f(tx.edit::<TextInput>(self.inp));
        tx.commit_into(&mut changes);
        self.web.commit(&self.store, &changes).expect("browser DOM");
    }

    fn request(&mut self, sel: TextSelection, selection_gen: u32) {
        self.edit(|e| {
            e.selection_start(sel.anchor)
                .selection_end(sel.focus)
                .selection_gen(selection_gen);
        });
    }

    fn el(&self) -> web_sys::Element {
        self.container
            .query_selector("input,textarea")
            .expect("browser DOM")
            .expect("mounted control")
    }

    fn input(&self) -> web_sys::HtmlInputElement {
        self.el().dyn_into().expect("<input>")
    }

    fn dom_range(&self) -> (u32, u32) {
        let el = self.el();
        if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
            (i.selection_start().expect("browser DOM").expect("browser DOM"), i.selection_end().expect("browser DOM").expect("browser DOM"))
        } else {
            let t = el.dyn_ref::<web_sys::HtmlTextAreaElement>().expect("browser DOM");
            (t.selection_start().expect("browser DOM").expect("browser DOM"), t.selection_end().expect("browser DOM").expect("browser DOM"))
        }
    }

    fn fire(&self, target: &web_sys::EventTarget, name: &str) {
        let init = web_sys::EventInit::new();
        init.set_bubbles(true);
        let ev = web_sys::Event::new_with_event_init_dict(name, &init).expect("browser DOM");
        target.dispatch_event(&ev).expect("browser DOM");
    }

    fn compose(&self, name: &str, data: &str) {
        let init = web_sys::CompositionEventInit::new();
        init.set_bubbles(true);
        init.set_data(data);
        let ev = web_sys::CompositionEvent::new_with_event_init_dict(name, &init).expect("browser DOM");
        self.el().dispatch_event(&ev).expect("browser DOM");
    }

    fn drain(&mut self) -> Vec<(TextInputEvent, String, Option<TextSelection>)> {
        let mut buf = EventBatchBuf::new();
        self.web.drain_events(&mut buf);
        buf.as_validated()
            .iter()
            .filter(|ev| ev.node() == self.inp)
            .filter_map(|ev| {
                Some((text_input_event(&ev)?, ev.text().to_owned(), text_input_selection(&ev)))
            })
            .collect()
    }

    fn selection_events(&mut self) -> Vec<TextSelection> {
        self.drain()
            .into_iter()
            .filter(|(k, _, _)| *k == TextInputEvent::SelectionChange)
            .filter_map(|(_, _, s)| s)
            .collect()
    }
}

impl Drop for Dom {
    fn drop(&mut self) {
        self.container.remove();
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
        vec![
            (TextInputEvent::CompositionEnd, String::new(), None),
            (TextInputEvent::Change, "hello".into(), Some(TextSelection::new(1, 3))),
        ]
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
