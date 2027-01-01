//! A press says which modifiers were held, and a link only hears those it names.

use nativeview_tables::tables::KeyModifiers;
use wasm_bindgen::JsValue;

use super::*;

/// Clicks `target` and returns whether the surface prevented the browser's own action, which the
/// test never lets happen.
fn click(target: &web_sys::EventTarget, init: &str) -> bool {
    let js = format!(
        "let prevented = false;
         const stop = (ev) => {{ prevented = ev.defaultPrevented; ev.preventDefault(); }};
         window.addEventListener('click', stop, {{ once: true }});
         target.dispatchEvent(new MouseEvent('click', {{ bubbles: true, cancelable: true, detail: 1, ...{init} }}));
         return prevented;"
    );
    js_sys::Function::new_with_args("target", &js).call1(&JsValue::NULL, target).expect("a click").is_truthy()
}

#[wasm_bindgen_test]
fn a_press_carries_its_modifiers_and_a_link_takes_those_it_names() {
    let root = make_mount_container("nv-press-modifiers");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(root.clone());
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<Interaction>(node).listen(InteractionEvent::Press);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("mount");
    let el = query_node(&root, node).expect("the node");
    let link = web_sys::window().expect("window").document().expect("document").create_element("a").expect("a link");
    link.set_attribute("href", "/elsewhere").expect("href");
    el.append_child(&link).expect("append");

    // Modifiers and click count of every press, and whether the browser still acts.
    fn press(backend: &mut WebBackend, target: &web_sys::Element, init: &str) -> (Vec<(KeyModifiers, u32)>, bool) {
        let prevented = click(target, init);
        let mut events = EventBatchBuf::new();
        backend.drain_events(&mut events);
        let presses: Vec<_> = events
            .as_validated()
            .iter()
            .filter(|ev| ev.interaction() == Some(InteractionEvent::Press))
            .map(|ev| (KeyModifiers::held(ev.flags()), ev.click_count()))
            .collect();
        (presses, prevented)
    }
    let (none, alt, meta) = (KeyModifiers::NONE, KeyModifiers::ALT, KeyModifiers::META);

    assert_eq!(press(&mut backend, &el, "{}"), (vec![(none, 1)], false));
    assert_eq!(press(&mut backend, &el, "{ altKey: true }"), (vec![(alt, 1)], false), "no link, so nobody else wants it");
    assert_eq!(press(&mut backend, &el, "{ metaKey: true, altKey: true }"), (vec![(meta | alt, 1)], false));

    assert_eq!(press(&mut backend, &link, "{}"), (vec![(none, 1)], true));
    assert_eq!(press(&mut backend, &link, "{ altKey: true }"), (vec![], false), "the link names nothing");

    let mut tx = store.tx();
    tx.edit::<Interaction>(node).press_modifiers(alt);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("name Alt");
    let mut press = |init: &str| press(&mut backend, &link, init);
    assert_eq!(press("{ altKey: true }"), (vec![(alt, 1)], true), "one press, and the browser does nothing");
    assert_eq!(press("{ metaKey: true }"), (vec![], false), "Command stays with the browser");
    assert_eq!(press("{ altKey: true, metaKey: true }"), (vec![], false));
    assert_eq!(press("{}"), (vec![(none, 1)], true));
    drop(backend);
    root.remove();
}
