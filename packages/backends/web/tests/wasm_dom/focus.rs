use nativeview_backend_web::{WebTableCaps, WebTableSystem};
use nativeview_store::{NvTable, TableSlot};

use super::*;

/// A click without the browser's own press focus, as in Safari.
fn click_without_focus(el: &web_sys::Element, detail: i32) {
    let window = web_sys::window().expect("window");
    let event = web_sys::MouseEvent::new("click").expect("event");
    event.init_mouse_event_with_can_bubble_arg_and_cancelable_arg_and_view_arg_and_detail_arg(
        "click", true, true, Some(&window), detail,
    );
    el.dispatch_event(&event).expect("dispatch");
}

#[wasm_bindgen_test]
fn a_pressed_button_has_focus_also_where_the_browser_gives_it_none() {
    let container = make_mount_container("nv-wasm-dom-press-focus");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());
    let (button, keeper, other) = {
        let mut tx = store.tx();
        let nodes = [tx.create(), tx.create(), tx.create()];
        for node in nodes {
            tx.edit::<Interaction>(node).focusable(true).listen(InteractionEvent::Press);
        }
        tx.edit::<Interaction>(nodes[1]).keep_focus_on_press(true);
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut changes);
        (nodes[0], nodes[1], nodes[2])
    };
    backend.commit(&store, &changes).expect("mount");
    let element = |id| query_node(&container, id).expect("mounted");
    let document = web_sys::window().and_then(|w| w.document()).expect("document");
    let has_focus = |id| document.active_element().is_some_and(|active| active.is_same_node(Some(&element(id))));
    let blur = || {
        let active = document.active_element().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
        let _ = active.expect("an element").blur();
    };

    blur();
    click_without_focus(&element(button), 1);
    assert!(has_focus(button), "a press gives focus");

    blur();
    click_without_focus(&element(button), 0);
    assert!(!has_focus(button), "a click by script does not");

    click_without_focus(&element(keeper), 1);
    assert!(!has_focus(keeper), "`keep_focus_on_press` keeps focus where it was");

    let _ = element(other).dyn_into::<web_sys::HtmlElement>().expect("html").focus();
    click_without_focus(&element(button), 1);
    assert!(has_focus(other), "focus that was put somewhere else stays there");

    drop(backend);
    container.remove();
}

/// A node that holds a document of its own, like a web view.
#[derive(NvTable)]
#[nv_table(name = "nv.test.wasm_dom.nested_document", storage = "sparse")]
#[allow(dead_code)]
struct NestedDocument {
    #[effect(realize)]
    present: bool,
}

struct NestedDocumentSystem;
impl WebTableSystem for NestedDocumentSystem {
    fn slot(&self) -> TableSlot {
        NestedDocument::slot()
    }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
    }
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("iframe")
    }
}

#[wasm_bindgen_test]
fn a_nested_document_keeps_focus_until_it_goes_away() {
    let container = make_mount_container("nv-wasm-dom-nested-focus");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());
    backend.table_registry_mut().register(NestedDocumentSystem);
    let (frame, label, button) = {
        let mut tx = store.tx();
        let nodes = [tx.create(), tx.create(), tx.create()];
        tx.edit::<NestedDocument>(nodes[0]).present(true);
        tx.edit::<TextContent>(nodes[1]).text("Nothing chosen");
        tx.edit::<Interaction>(nodes[2]).focusable(true).disabled(true).listen(InteractionEvent::Press);
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut changes);
        (nodes[0], nodes[1], nodes[2])
    };
    backend.commit(&store, &changes).expect("mount");
    let document = web_sys::window().and_then(|w| w.document()).expect("document");
    let has_focus = |id| {
        let el = query_node(&container, id);
        document.active_element().is_some_and(|active| active.is_same_node(el.as_deref()))
    };
    let _ = query_node(&container, frame)
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
        .expect("frame")
        .focus();
    assert!(has_focus(frame), "the browser lets a frame take focus");

    // What a message from the page does: the app shows the choice and enables its button.
    let mut tx = store.tx();
    tx.edit::<TextContent>(label).text("Harbor kiosk");
    tx.edit::<Interaction>(button).disabled(false);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("update");
    assert!(has_focus(frame), "an update beside the frame leaves the focus in it");

    let mut tx = store.tx();
    tx.set_children(NodeId::ROOT, &[label, button]);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("remove");
    assert!(has_focus(button), "focus moves on once the frame is gone");

    drop(backend);
    container.remove();
}
