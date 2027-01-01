//! A key that a surface hears while the focus is in an element beside it.

use wasm_bindgen::JsValue;

use super::menu_requests::fire;
use super::*;

/// Runs `make` with a new `<div>` beside the surface and returns the element it returns.
fn beside(make: &str) -> (web_sys::Element, web_sys::Element) {
    let host = make_mount_container("nv-keys-beside");
    let inner = js_sys::Function::new_with_args("host", make).call1(&JsValue::NULL, &host).expect("an element");
    (host, inner.unchecked_into())
}

#[wasm_bindgen_test]
fn a_key_says_that_somebody_types_outside_the_surface() {
    let root = make_mount_container("nv-keys-surface");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(root.clone());
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<Interaction>(node).listen(InteractionEvent::KeyDown).global_key_target(true).focusable(true);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("mount");

    let mut heard = |target: &web_sys::EventTarget| {
        fire(target, "KeyboardEvent", "keydown", "{ key: 'a', code: 'KeyA', composed: true }");
        let mut events = EventBatchBuf::new();
        backend.drain_events(&mut events);
        let keys: Vec<_> = events
            .as_validated()
            .iter()
            .filter(|ev| ev.interaction() == Some(InteractionEvent::KeyDown))
            .map(|ev| (ev.in_text_input(), ev.outside_surface()))
            .collect();
        assert_eq!(keys.len(), 1, "one key");
        keys[0]
    };
    let in_shadow = |mode: &str, tag: &str| {
        format!(
            "const at = host.appendChild(document.createElement('x-panel'));
             const field = at.attachShadow({{ mode: '{mode}' }}).appendChild(document.createElement('{tag}'));
             return field;"
        )
    };
    for (what, make, expected) in [
        ("input", "return host.appendChild(document.createElement('input'))".to_owned(), (true, true)),
        ("textarea", "return host.appendChild(document.createElement('textarea'))".to_owned(), (true, true)),
        (
            "words in an edited text",
            "host.innerHTML = '<p contenteditable=\"true\"><b>words</b></p>'; return host.querySelector('b')".to_owned(),
            (true, true),
        ),
        ("checkbox", "host.innerHTML = '<input type=\"checkbox\">'; return host.firstChild".to_owned(), (false, true)),
        ("button", "return host.appendChild(document.createElement('button'))".to_owned(), (false, true)),
        ("input in an open shadow root", in_shadow("open", "input"), (true, true)),
        // Nobody can look into it, so all a key can say is that it is not for the surface.
        ("input in a closed shadow root", in_shadow("closed", "input"), (false, true)),
    ] {
        let (host, target) = beside(&make);
        assert_eq!(heard(&target), expected, "{what}");
        host.remove();
    }
    let document = web_sys::window().expect("window").document().expect("document");
    assert_eq!(heard(&document.body().expect("body")), (false, false), "nothing has the focus");
    assert_eq!(heard(&document.document_element().expect("html")), (false, false));
    assert_eq!(heard(&query_node(&root, node).expect("the node")), (false, false), "a node of the surface");
    drop(backend);
    root.remove();
}
