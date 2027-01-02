//! `attach_menu_requests`: one gesture makes one request, and a key pressed in the middle of the
//! gesture does not make its trailing `contextmenu` a second one. Scripted events are untrusted, so
//! the trailing `click` is covered by the trusted input of `hosts/web-shell/e2e`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::runtime::LONG_PRESS_MS;
use nativeview_backend_web::menu_request::attach_menu_requests;
use nativeview_backend_web::MenuInput;

use super::*;

/// Dispatches `new Type(name, init)` on `target`; returns whether its default was prevented.
pub(super) fn fire(target: &web_sys::EventTarget, constructor: &str, name: &str, init: &str) -> bool {
    let js = format!(
        "const ev = new {constructor}('{name}', {{ bubbles: true, cancelable: true, ...{init} }});\
         target.dispatchEvent(ev); return ev.defaultPrevented;"
    );
    let result = js_sys::Function::new_with_args("target", &js).call1(&wasm_bindgen::JsValue::NULL, target);
    result.expect("dispatch").is_truthy()
}

async fn sleep(ms: u32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let window = web_sys::window().expect("window");
        window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms as i32).expect("setTimeout");
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

#[wasm_bindgen_test]
async fn a_key_during_a_held_menu_does_not_make_the_gesture_ask_twice() {
    const TOUCH: &str = "{ pointerId: 7, pointerType: 'touch', isPrimary: true, button: 0, buttons: 1 }";
    const LIFTED: &str = "{ pointerId: 7, pointerType: 'touch', isPrimary: true, button: 0, buttons: 0 }";
    const BY_TOUCH: &str = "{ pointerType: 'touch', button: 0 }";
    const BY_KEY: &str = "{ pointerType: '', button: 0 }";
    let root = make_mount_container("nv-wasm-dom-menu-requests");
    let requests: Rc<RefCell<Vec<MenuInput>>> = Rc::default();
    let log = Rc::clone(&requests);
    let guards = attach_menu_requests(&root, |_, _| Some(()), move |(), request| log.borrow_mut().push(request.source.input));
    let take = || std::mem::take(&mut *requests.borrow_mut());
    for key in ["Shift", "Escape", "a"] {
        let key = format!("{{ key: '{key}' }}");
        fire(&root, "PointerEvent", "pointerdown", TOUCH);
        sleep(LONG_PRESS_MS + 50).await;
        assert_eq!(take(), [MenuInput::Touch], "the long press asks");
        fire(&root, "KeyboardEvent", "keydown", &key);
        assert!(fire(&root, "PointerEvent", "contextmenu", BY_TOUCH), "{key}: the browser opens no menu of its own");
        assert!(fire(&root, "Event", "touchend", "{}"), "{key}: and derives no click");
        assert!(take().is_empty(), "{key}: the contact is still down, this is the same gesture");
        // Lifted, the next key is a new input and may ask for a menu itself.
        fire(&root, "PointerEvent", "pointerup", LIFTED);
        fire(&root, "KeyboardEvent", "keydown", "{ key: 'ContextMenu' }");
        fire(&root, "PointerEvent", "contextmenu", BY_KEY);
        assert_eq!(take(), [MenuInput::Keyboard], "{key}");
    }
    drop(guards);
    root.remove();
}

#[wasm_bindgen_test]
fn a_menu_request_stops_at_the_open_layer_including_its_root() {
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
    let root = make_mount_container("nv-layer-menu");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(root.clone());
    let mut tx = store.tx();
    let (row, pop, child) = (tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[row]);
    tx.set_children(row, &[pop]);
    tx.set_children(pop, &[child]);
    tx.edit::<Interaction>(row).listen(InteractionEvent::ContextMenu);
    tx.edit::<Overlay>(pop).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN | OverlayFlags::MANUAL);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("mount");
    for own in [false, true] {
        if own {
            let mut tx = store.tx();
            tx.edit::<Interaction>(pop).listen(InteractionEvent::ContextMenu);
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("listen");
        }
        let target = query_node(&root, child).expect("popup child");
        assert_eq!(fire(&target, "PointerEvent", "contextmenu", "{pointerType:'mouse',button:2}"), own);
        let mut events = EventBatchBuf::new();
        backend.drain_events(&mut events);
        let requests: Vec<_> = events.as_validated().iter()
            .filter(|ev| ev.interaction() == Some(InteractionEvent::ContextMenu)).map(|ev| ev.node()).collect();
        assert_eq!(requests, own.then_some(pop).into_iter().collect::<Vec<_>>());
    }
    drop(backend);
    root.remove();
}

#[wasm_bindgen_test]
async fn a_listener_for_a_finger_leaves_the_mouse_to_the_browser() {
    use nativeview_abi::{EventFlags, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH};
    use nativeview_tables::tables::MenuInputs;
    const MOUSE: &str = "{ pointerType: 'mouse', button: 2, altKey: true }";
    const KEY: &str = "{ pointerType: '', button: 0 }";
    let root = make_mount_container("nv-menu-inputs");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(root.clone());
    let mut tx = store.tx();
    let (outer, inner) = (tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[outer]);
    tx.set_children(outer, &[inner]);
    tx.edit::<Interaction>(inner).listen(InteractionEvent::ContextMenu).menu_inputs(MenuInputs::TOUCH);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("mount");
    let el = query_node(&root, inner).expect("the node");
    fn heard(backend: &mut WebBackend) -> Vec<(NodeId, MenuInput, u8, EventFlags)> {
        let mut events = EventBatchBuf::new();
        backend.drain_events(&mut events);
        let menus = events.as_validated().iter().filter(|ev| ev.interaction() == Some(InteractionEvent::ContextMenu));
        let (target_norm, modifiers) = (EventFlags::TARGET_LOCAL_NORM, EventFlags::modifiers);
        menus
            .map(|ev| {
                assert!(ev.flags().contains(target_norm) || ev.target_norm_x().is_none());
                (ev.node(), ev.menu_input(), ev.pointer_type(), modifiers(ev.flags()))
            })
            .collect()
    }
    for (what, init) in [("a right click", MOUSE), ("the menu key", KEY)] {
        fire(&el, "PointerEvent", "pointerdown", "{ pointerId: 1, pointerType: 'mouse', isPrimary: true, button: 2, buttons: 2 }");
        assert!(!fire(&el, "PointerEvent", "contextmenu", init), "{what} opens the menu of the browser");
        fire(&el, "PointerEvent", "pointerup", "{ pointerId: 1, pointerType: 'mouse', isPrimary: true, button: 2, buttons: 0 }");
        assert_eq!(heard(&mut backend), [], "{what}");
    }
    for (name, kind) in [("touch", NV_POINTER_TYPE_TOUCH), ("pen", NV_POINTER_TYPE_PEN)] {
        let contact = |buttons: u8| format!("{{ pointerId: 7, pointerType: '{name}', isPrimary: true, button: 0, buttons: {buttons} }}");
        fire(&el, "PointerEvent", "pointerdown", &contact(1));
        sleep(LONG_PRESS_MS + 50).await;
        assert_eq!(heard(&mut backend), [(inner, MenuInput::Touch, kind, EventFlags::EMPTY)], "{name}");
        assert!(fire(&el, "PointerEvent", "contextmenu", &format!("{{ pointerType: '{name}' }}")), "the same gesture");
        fire(&el, "PointerEvent", "pointerup", &contact(0));
        assert_eq!(heard(&mut backend), []);
    }

    // What the inner node does not take goes to the node around it.
    let mut tx = store.tx();
    tx.edit::<Interaction>(outer).listen(InteractionEvent::ContextMenu);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("listen");
    let mouse = NV_POINTER_TYPE_MOUSE;
    // The long press above has ended only once something else goes down.
    fire(&el, "PointerEvent", "pointerdown", "{ pointerId: 1, pointerType: 'mouse', isPrimary: true, button: 2, buttons: 2 }");
    assert!(fire(&el, "PointerEvent", "contextmenu", MOUSE));
    assert_eq!(heard(&mut backend), [(outer, MenuInput::Pointer, mouse, EventFlags::MOD_ALT)]);
    fire(&el, "PointerEvent", "pointerup", "{ pointerId: 1, pointerType: 'mouse', isPrimary: true, button: 2, buttons: 0 }");
    fire(&el, "KeyboardEvent", "keydown", "{ key: 'ContextMenu' }");
    assert!(fire(&el, "PointerEvent", "contextmenu", KEY));
    assert_eq!(heard(&mut backend), [(outer, MenuInput::Keyboard, mouse, EventFlags::EMPTY)]);
    fire(&el, "PointerEvent", "pointerdown", "{ pointerId: 7, pointerType: 'touch', isPrimary: true, button: 0, buttons: 1 }");
    assert!(fire(&el, "PointerEvent", "contextmenu", "{ pointerType: 'touch' }"));
    assert_eq!(heard(&mut backend), [(inner, MenuInput::Touch, NV_POINTER_TYPE_TOUCH, EventFlags::EMPTY)]);
    drop(backend);
    root.remove();
}

#[wasm_bindgen_test]
fn detached_touch_guards_live_through_the_drag_and_no_longer() {
    use nativeview_engine::tracker::PointerType;
    for (name, kind) in [("touch", PointerType::Touch), ("pen", PointerType::Pen)] {
        let down = format!("{{pointerId:7,pointerType:'{name}',isPrimary:true,button:0,buttons:1}}");
        test_contact_lifetime(kind, &down);
    }
}

fn test_contact_lifetime(kind: nativeview_engine::tracker::PointerType, down: &str) {
    use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey};
    let win = web_sys::window().expect("browser");
    let doc = win.document().expect("document");
    let background = doc.body().expect("background");
    for end in ["pointerup", "pointercancel", "touchend", "touchcancel", "hidden", "detach"] {
        let root = make_mount_container("nv-detached-handle");
        let mut backend = WebBackend::mount_into(root.clone());
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let (card, grip) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[card]);
        tx.set_children(card, &[grip]);
        for id in [card, grip] {
            tx.edit::<Interaction>(id).listen(InteractionEvent::PointerDown).listen(InteractionEvent::LostPointerCapture);
        }
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("mount");
        let target = query_node(&root, grip).expect("grip");
        let owner = query_node(&root, card).expect("card");
        fire(&target, "PointerEvent", "pointerdown", down);
        assert!(!fire(&target, "Event", "touchmove", "{}"), "idle touch can scroll");
        assert!(!fire(&background, "Event", "touchmove", "{}"));
        // The browser refuses setPointerCapture for a synthetic pointer.
        js_sys::Reflect::set(&owner, &"setPointerCapture".into(), &js_sys::Function::new_no_args("")).expect("capture");
        backend.request_pointer_capture(PointerCaptureRequest {
            key: PointerKey::new(kind, 7), node: card, capture: true, after_down: true,
        });
        assert!(fire(&background, "Event", "touchmove", "{}"), "{kind:?} must guard other contacts");
        fire(&win, "Event", "blur", "{}");
        fire(&doc, "Event", "visibilitychange", "{}");
        assert!(fire(&target, "Event", "touchmove", "{}"), "focus can move without ending capture");
        let mut tx = store.tx();
        tx.set_children(card, &[]);
        tx.remove(grip);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("remove grip");
        assert!(!target.is_connected());
        assert!(fire(&target, "Event", "touchmove", "{}"), "the detached grip still guards its touch");
        match end {
            "hidden" => {
                let hide = js_sys::Function::new_no_args(
                    "Object.defineProperty(document,'hidden',{configurable:true,value:true});\
                     try { document.dispatchEvent(new Event('visibilitychange')) } finally { delete document.hidden }"
                );
                hide.call0(&wasm_bindgen::JsValue::NULL).expect("hide");
            }
            "detach" => backend.detach_dom(),
            "touchend" | "touchcancel" => { fire(&target, "TouchEvent", end, "{}"); }
            _ => { fire(&owner, "PointerEvent", end, down); }
        }
        assert!(!fire(&target, "Event", "touchmove", "{}"), "guard survived {end}");
        assert!(!fire(&background, "Event", "touchmove", "{}"), "page blocked after {end}");
        drop(backend);
        root.remove();
    }
}

#[wasm_bindgen_test]
fn menu_takeover_ends_only_its_press_until_the_next_down() {
    use InteractionEvent::{ContextMenu, PointerCancel, PointerDown, PointerMove, PointerUp};
    for kind in ["touch", "pen"] {
        let root = make_mount_container("nv-menu-takeover");
        let mut backend = WebBackend::mount_into(root.clone());
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let card = tx.create();
        tx.set_children(NodeId::ROOT, &[card]);
        tx.edit::<Interaction>(card).listen(PointerDown).listen(PointerMove)
            .listen(PointerUp).listen(PointerCancel).listen(ContextMenu);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("mount");
        let target = query_node(&root, card).expect("card");
        let send = |name: &str, id: u32| {
            let init = format!("{{pointerId:{id},pointerType:'{kind}',isPrimary:{},button:0,buttons:{}}}",
                id == 7, u8::from(!matches!(name, "pointerup" | "pointercancel")));
            fire(&target, "PointerEvent", name, &init);
        };
        let take = |backend: &mut WebBackend| {
            let mut events = EventBatchBuf::new();
            backend.drain_events(&mut events);
            events.as_validated().iter().filter_map(|e| e.interaction()).collect::<Vec<_>>()
        };
        for terminal in [Some("pointerup"), Some("pointercancel"), None] {
            send("pointerdown", 7);
            send("contextmenu", 7);
            send("pointermove", 7);
            assert_eq!(take(&mut backend), [PointerDown, PointerCancel, ContextMenu]);
            send("pointerdown", 8);
            send("pointermove", 8);
            send("pointermove", 7);
            send("pointerup", 8);
            if let Some(terminal) = terminal {
                send(terminal, 7);
            }
            assert_eq!(take(&mut backend), [PointerDown, PointerMove, PointerUp]);
            send("pointerdown", 7);
            send("pointerup", 7);
            assert_eq!(take(&mut backend), [PointerDown, PointerUp]);
        }
        drop(backend);
        root.remove();
    }
}
