//! An app answers inside the browser's event: it hears of the change, writes the field, and the
//! field is painted before the event ends. Every event of a field has to survive that.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-text-input-web --target wasm32-unknown-unknown --test wasm_answers`

#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_engine::Viewport;
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::register_core_tables;
use nativeview_text_input::{
    TextInput, TextInputEvent, TextInputSpan, TextInputSpans, TextInputValue,
};
use nativeview_text_input_web::TextInputWebSystem;
use nativeview_view::{Node, Prop, table_value};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::HtmlElement;

wasm_bindgen_test_configure!(run_in_browser);

/// A message box: it sends on Enter and empties itself, and makes the first letter bold.
struct Chat {
    host: web_sys::Element,
    session: Rc<RefCell<WebAppSession>>,
    sent: Rc<RefCell<Vec<String>>>,
    text: Rc<RefCell<String>>,
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.host.remove();
    }
}

impl Chat {
    fn new(rich: bool) -> Self {
        register_core_tables();
        let doc = web_sys::window()
            .expect("window")
            .document()
            .expect("document");
        let host = doc.create_element("div").expect("div");
        doc.body()
            .expect("body")
            .append_child(&host)
            .expect("append");
        let (sent, text) = (
            Rc::new(RefCell::new(Vec::new())),
            Rc::new(RefCell::new(String::new())),
        );
        let (outbox, latest) = (Rc::clone(&sent), Rc::clone(&text));
        let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
            let value = LocalSignal::new(String::new());
            let row = Prop::Derived(Box::new(move || TextInputValue {
                value: value.get(),
                rich,
                spans: rich.then(|| {
                    let first = value.get().chars().next().map_or(0, char::len_utf8) as u32;
                    TextInputSpans::from_spans(
                        (first > 0).then(|| TextInputSpan::new(0, first).with_font_weight(700)),
                    )
                }),
                ..TextInputValue::default()
            }));
            let field = Node::new()
                .with(table_value::<TextInputValue, _>(row))
                .on_event::<TextInput>(TextInputEvent::Change, move |cx| {
                    cx.event().text().clone_into(&mut latest.borrow_mut());
                    value.set(cx.event().text().to_owned());
                })
                .on_event::<TextInput>(TextInputEvent::Submit, move |cx| {
                    outbox.borrow_mut().push(cx.event().text().to_owned());
                    value.set(String::new());
                });
            // Stands in for a second person who writes.
            let others = Node::new().on_key(InteractionEvent::KeyUp, move |cx| {
                value.set(cx.event().key().to_owned());
            });
            Node::new().child(field).child(others)
        });
        let mut backend = WebBackend::mount_into(host.clone());
        backend.register_table_system(TextInputWebSystem::new());
        let viewport = Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        };
        let session = WebAppSession::new_reactive(SurfaceId::ROOT, app, |_| {}, backend, viewport);
        let session = Rc::new(RefCell::new(session));
        // As `start_surface_app` does: the app runs inside the browser's event.
        let weak = Rc::downgrade(&session);
        session.borrow_mut().backend_mut().set_on_event(move || {
            if let Some(session) = weak.upgrade()
                && let Ok(mut session) = session.try_borrow_mut()
            {
                session.pump_events().expect("pump");
            }
        });
        session.borrow_mut().render_initial().expect("render");
        Self {
            host,
            session,
            sent,
            text,
        }
    }

    fn field(&self) -> HtmlElement {
        let field = self
            .host
            .query_selector("input,[data-nv-rich]")
            .expect("query");
        field.expect("field").unchecked_into()
    }

    fn shown(&self) -> String {
        let field = self.field();
        match field.dyn_ref::<web_sys::HtmlInputElement>() {
            Some(input) => input.value(),
            None => field.text_content().unwrap_or_default(),
        }
    }

    fn fire(&self, event: &web_sys::Event) {
        self.field().dispatch_event(event).expect("dispatch");
        self.session
            .borrow_mut()
            .pump_events()
            .expect("the session survived");
    }

    fn input(&self, kind: &str, data: Option<&str>) {
        if let Some(input) = self.field().dyn_ref::<web_sys::HtmlInputElement>() {
            input.set_value(&format!("{}{}", input.value(), data.unwrap_or_default()));
        }
        for name in ["beforeinput", "input"] {
            let init = web_sys::InputEventInit::new();
            init.set_bubbles(true);
            init.set_cancelable(name == "beforeinput");
            init.set_input_type(kind);
            init.set_data(data);
            self.fire(&web_sys::InputEvent::new_with_event_init_dict(name, &init).expect("event"));
        }
    }

    fn key(&self, key: &str, meta: bool) {
        let init = web_sys::KeyboardEventInit::new();
        init.set_bubbles(true);
        init.set_cancelable(true);
        init.set_key(key);
        init.set_meta_key(meta);
        let event = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init);
        self.fire(&event.expect("event"));
    }

    fn others_write(&self, text: &str) {
        let init = web_sys::KeyboardEventInit::new();
        init.set_bubbles(true);
        init.set_key(text);
        let event = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keyup", &init);
        let others = self.field().next_element_sibling().expect("others");
        others
            .dispatch_event(&event.expect("event"))
            .expect("dispatch");
        self.session
            .borrow_mut()
            .pump_events()
            .expect("the session survived");
    }

    fn compose(&self, name: &str, data: &str) {
        let init = web_sys::CompositionEventInit::new();
        init.set_bubbles(true);
        init.set_data(data);
        let event = web_sys::CompositionEvent::new_with_event_init_dict(name, &init);
        self.fire(&event.expect("event"));
    }
}

#[wasm_bindgen_test]
fn enter_sends_and_the_app_may_empty_the_field_at_once() {
    for rich in [false, true] {
        let chat = Chat::new(rich);
        chat.field().focus().expect("focus");
        for message in ["hello", "again"] {
            chat.input("insertText", Some(message));
            assert_eq!(*chat.text.borrow(), message, "rich {rich}");
            chat.key("Enter", false);
            assert_eq!(
                chat.sent.borrow().last().map(String::as_str),
                Some(message),
                "rich {rich}"
            );
            assert_eq!(chat.shown(), "", "rich {rich}");
        }
        assert_eq!(chat.sent.borrow().len(), 2);
    }
}

/// Two people write in one field, one of them with an input method.
#[wasm_bindgen_test]
fn what_others_write_while_the_user_composes_stays() {
    for rich in [false, true] {
        let chat = Chat::new(rich);
        chat.field().focus().expect("focus");
        chat.input("insertText", Some("hello"));
        chat.compose("compositionstart", "");
        match chat.field().dyn_ref::<web_sys::HtmlInputElement>() {
            Some(input) => input.set_value("helloに"),
            None => chat
                .field()
                .last_child()
                .expect("run")
                .set_text_content(Some("elloに")),
        }
        chat.compose("compositionupdate", "に");
        chat.others_write("NEW hello");
        assert_eq!(
            chat.shown(),
            "helloに",
            "rich {rich}: the browser owns the text"
        );
        chat.compose("compositionend", "に");
        let known = chat.text.borrow().clone();
        assert_eq!(
            (chat.shown().as_str(), known.as_str()),
            ("NEW helloに", "NEW helloに"),
            "rich {rich}"
        );
    }
}

#[wasm_bindgen_test]
fn an_app_that_formats_every_change_hears_every_event() {
    let chat = Chat::new(true);
    let field = chat.field();
    field.focus().expect("focus");
    let selection = web_sys::window()
        .expect("window")
        .get_selection()
        .expect("selection");
    let selection = selection.expect("selection");
    for letter in ["a", "b", "c"] {
        chat.input("insertText", Some(letter));
    }
    assert_eq!(
        (chat.shown().as_str(), chat.text.borrow().as_str()),
        ("abc", "abc")
    );
    // Composed text.
    chat.compose("compositionstart", "");
    let text = field
        .last_child()
        .and_then(|run| run.first_child())
        .expect("text");
    text.set_node_value(Some("bcに"));
    chat.compose("compositionupdate", "に");
    chat.compose("compositionend", "に");
    assert_eq!(
        (chat.shown().as_str(), chat.text.borrow().as_str()),
        ("abcに", "abcに")
    );
    chat.key("z", true);
    assert_eq!(
        (chat.shown().as_str(), chat.text.borrow().as_str()),
        ("abc", "abc")
    );
    // Cut everything.
    selection.select_all_children(&field).expect("select");
    let init = web_sys::ClipboardEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_clipboard_data(Some(&web_sys::DataTransfer::new().expect("data")));
    let cut = web_sys::ClipboardEvent::new_with_event_init_dict("cut", &init).expect("event");
    chat.fire(&cut);
    assert_eq!(
        (chat.shown().as_str(), chat.text.borrow().as_str()),
        ("", "")
    );
    field.blur().expect("blur");
    chat.session
        .borrow_mut()
        .pump_events()
        .expect("the session survived");
}
