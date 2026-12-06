//! Browser glue: `nvProps`, the [`WEB_EVENT`] bridge and console diagnostics.

use std::borrow::Cow;

use nativeview_backend_web::{BridgedEvent, NativeEventBridge};
use nativeview_native_component::WEB_EVENT;
use wasm_bindgen::{JsCast, JsValue};

use crate::COMPONENT_ATTR;

pub(crate) fn warn(message: &str) {
    web_sys::console::warn_1(&JsValue::from_str(message));
}

/// Hands `props` to the element as `el.nvProps` (a fresh `Uint8Array`, so property setters run).
pub(crate) fn set_props(el: &web_sys::Element, props: &[u8]) {
    let _ = js_sys::Reflect::set(el, &JsValue::from_str("nvProps"), &js_sys::Uint8Array::from(props));
}

/// The component element's own [`WEB_EVENT`] (dispatched on itself, bubbling) becomes the custom
/// event `detail.name` with payload `detail.data` on its node, delivered target-only.
pub(crate) static BRIDGES: [NativeEventBridge; 1] =
    [NativeEventBridge { event: WEB_EVENT, capture: false, bubbles: false, map: component_event }];

fn component_event(ev: &web_sys::Event, el: &web_sys::Element) -> Option<BridgedEvent> {
    if !el.has_attribute(COMPONENT_ATTR) {
        return None;
    }
    let detail = ev.dyn_ref::<web_sys::CustomEvent>()?.detail();
    let name = js_sys::Reflect::get(&detail, &JsValue::from_str("name")).ok()?.as_string()?;
    let data = js_sys::Reflect::get(&detail, &JsValue::from_str("data"))
        .ok()
        .and_then(|d| d.dyn_into::<js_sys::Uint8Array>().ok())
        .map(|d| d.to_vec())
        .unwrap_or_default();
    // An enclosing component element must not report it a second time.
    ev.stop_propagation();
    Some(BridgedEvent { name: Cow::Owned(name), data })
}
