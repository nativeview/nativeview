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
fn fire(target: &web_sys::EventTarget, constructor: &str, name: &str, init: &str) -> bool {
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
    let guards = attach_menu_requests(&root, |_| Some(()), move |(), request| log.borrow_mut().push(request.input));
    let take = || std::mem::take(&mut *requests.borrow_mut());
    for key in ["Shift", "Escape", "a"] {
        let key = format!("{{ key: '{key}' }}");
        fire(&root, "PointerEvent", "pointerdown", TOUCH);
        sleep(LONG_PRESS_MS as u32 + 50).await;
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
