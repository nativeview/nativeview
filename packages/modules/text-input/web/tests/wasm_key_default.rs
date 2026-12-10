//! Real headless-Chrome `wasm32` tests for the app's `KeyDown` `cx.prevent_default()` inside
//! text controls: a reactive app (`WebAppSession`) listens for `KeyDown` on a `<textarea>` /
//! `<input>`, and the browser's `KeyboardEvent.defaultPrevented` is `true` exactly when the
//! listener called `prevent_default()` (`Tab` / `Shift+Tab` focus moves, native undo,
//! browser shortcuts), and `false` when it only called `stop_propagation()` or neither, so typing
//! and native editing stay intact.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-text-input-web --target wasm32-unknown-unknown --test wasm_key_default`

#![cfg(target_arch = "wasm32")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::WebBackend;
use nativeview_backend_web_runtime::WebAppSession;
use nativeview_engine::Viewport;
use nativeview_tables::tables::register_core_tables;
use nativeview_text_input::TextInput;
use nativeview_text_input_web::TextInputWebSystem;
use nativeview_view::{table_fn, Node};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

/// What the app's `KeyDown` listener does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Listener {
    PreventDefault,
    StopPropagation,
    Nothing,
}

struct Mounted {
    host: web_sys::Element,
    _session: Rc<RefCell<WebAppSession>>,
    policy: Rc<Cell<Listener>>,
    seen: Rc<RefCell<Vec<String>>>,
}

impl Drop for Mounted {
    fn drop(&mut self) {
        self.host.remove();
    }
}

fn mount(id: &str, multiline: bool) -> Mounted {
    register_core_tables();
    let doc = web_sys::window().expect("window").document().expect("document");
    if let Some(old) = doc.get_element_by_id(id) {
        old.remove();
    }
    let host = doc.create_element("div").expect("browser DOM");
    host.set_id(id);
    doc.body().expect("body").append_child(&host).expect("browser DOM");

    let policy = Rc::new(Cell::new(Listener::Nothing));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (p, s) = (Rc::clone(&policy), Rc::clone(&seen));
    let sid = SurfaceId::ROOT;
    let app = ReactiveRuntimeApp::from_view(sid, move || {
        Node::new()
            .with(table_fn(move |tx, n| {
                tx.edit::<TextInput>(n).value("hello").multiline(multiline);
            }))
            .on_key(InteractionEvent::KeyDown, move |cx| {
                s.borrow_mut().push(cx.event().key().to_owned());
                match p.get() {
                    Listener::PreventDefault => cx.prevent_default(),
                    Listener::StopPropagation => cx.stop_propagation(),
                    Listener::Nothing => {}
                }
            })
    });
    let mut backend = WebBackend::mount_into(host.clone());
    backend.register_table_system(TextInputWebSystem::new());
    let viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    let session = Rc::new(RefCell::new(WebAppSession::new_reactive(sid, app, |_| {}, backend, viewport)));
    // The host loop of `start_surface_app`: dispatch synchronously inside the DOM listener, which
    // reports the app's key outcome back to it.
    let weak = Rc::downgrade(&session);
    session.borrow_mut().backend_mut().set_on_event(move || {
        if let Some(session) = weak.upgrade()
            && let Ok(mut guard) = session.try_borrow_mut()
        {
            guard.pump_events().expect("pump");
        }
    });
    session.borrow_mut().render_initial().expect("initial render");
    Mounted { host, _session: session, policy, seen }
}

impl Mounted {
    fn control(&self) -> web_sys::HtmlElement {
        self.host
            .query_selector("textarea,input")
            .expect("browser DOM")
            .expect("mounted text control")
            .dyn_into()
            .expect("element")
    }

    /// Dispatches a cancelable, bubbling `keydown` on the focused control; returns its
    /// `defaultPrevented` after every listener ran.
    fn key_down(&self, key: &str, code: &str, mods: &str) -> bool {
        let control = self.control();
        control.focus().expect("focus");
        let init = web_sys::KeyboardEventInit::new();
        init.set_key(key);
        init.set_code(code);
        init.set_bubbles(true);
        init.set_cancelable(true);
        init.set_composed(true);
        init.set_shift_key(mods.contains("Shift"));
        init.set_meta_key(mods.contains("Meta"));
        init.set_ctrl_key(mods.contains("Ctrl"));
        let ev = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &init)
            .expect("browser DOM");
        control.dispatch_event(&ev).expect("browser DOM");
        ev.default_prevented()
    }
}

const KEYS: [(&str, &str, &str); 8] = [
    ("Tab", "Tab", ""),
    ("Tab", "Tab", "Shift"),
    ("z", "KeyZ", "Meta"),
    ("z", "KeyZ", "Ctrl"),
    ("k", "KeyK", "Meta"),
    ("e", "KeyE", "Ctrl"),
    ("Enter", "Enter", "Ctrl"),
    ("a", "KeyA", ""),
];

fn assert_prevented_only_by_prevent_default(m: &Mounted, tag: &str) {
    assert_eq!(m.control().tag_name(), tag);
    for (policy, expected) in [
        (Listener::PreventDefault, true),
        (Listener::StopPropagation, false),
        (Listener::Nothing, false),
    ] {
        m.policy.set(policy);
        for (key, code, mods) in KEYS {
            m.seen.borrow_mut().clear();
            assert_eq!(
                m.key_down(key, code, mods),
                expected,
                "<{tag}> {mods}+{key} with the listener doing {policy:?}"
            );
            assert_eq!(*m.seen.borrow(), [key], "<{tag}> {mods}+{key}: the app saw the key down once");
        }
    }
}

#[wasm_bindgen_test]
fn textarea_key_down_prevent_default_reaches_the_dom_event() {
    let m = mount("nv-wasm-key-default-textarea", true);
    assert_prevented_only_by_prevent_default(&m, "TEXTAREA");
    // Typing stays native: the value is untouched by synthetic key downs either way.
    let textarea: web_sys::HtmlTextAreaElement = m.control().dyn_into().expect("<textarea>");
    assert_eq!(textarea.value(), "hello");
}

#[wasm_bindgen_test]
fn input_key_down_prevent_default_reaches_the_dom_event() {
    let m = mount("nv-wasm-key-default-input", false);
    assert_prevented_only_by_prevent_default(&m, "INPUT");
}
