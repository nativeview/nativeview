//! `wasm32` side of [`super`]: the `document.__nveHost` rendezvous record and its retained byte
//! channels. The cascade (`super::cascade`) and the key dispatcher (`super::keys`) live on it.

use std::cell::Cell;

use js_sys::{Array, Function, Set};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use super::DOCUMENT_HOST_PROTOCOL;

#[wasm_bindgen(inline_js = "
export function nve_document_host(doc, version) {
  const h = (doc.__nveHost ??= {});
  h.v ??= version;
  h.sheets ??= null;
  h.rules ??= new Set();
  h.styleNonce ??= undefined;
  h.fallbackStyles ??= {};
  h.surfaces ??= [];
  h.focusOwner ??= null;
  h.keyListener ??= null;
  h.replay ??= {};
  h.channels ??= new Map();
  return h;
}
export function nve_remove(list, item) {
  const i = list.indexOf(item);
  if (i >= 0) list.splice(i, 1);
}
function nve_channel(h, id) {
  let c = h.channels.get(id);
  if (!c) h.channels.set(id, (c = { last: undefined, subs: new Set() }));
  return c;
}
export function nve_publish(h, id, bytes) {
  const c = nve_channel(h, id);
  c.last = bytes;
  for (const f of [...c.subs]) {
    try { f(bytes.slice()); } catch (e) { console.error(e); }
  }
}
export function nve_subscribe(h, id, f) {
  const c = nve_channel(h, id);
  c.subs.add(f);
  if (c.last !== undefined) {
    try { f(c.last.slice()); } catch (e) { console.error(e); }
  }
}
export function nve_unsubscribe(h, id, f) {
  nve_channel(h, id).subs.delete(f);
}
")]
extern "C" {
    #[derive(Clone)]
    pub(super) type DocumentHost;

    fn nve_document_host(doc: &web_sys::Document, version: u32) -> DocumentHost;
    pub(super) fn nve_remove(list: &Array, item: &JsValue);
    fn nve_publish(host: &DocumentHost, id: u32, bytes: &js_sys::Uint8Array);
    fn nve_subscribe(host: &DocumentHost, id: u32, f: &Function);
    fn nve_unsubscribe(host: &DocumentHost, id: u32, f: &Function);

    #[wasm_bindgen(method, getter)]
    fn v(this: &DocumentHost) -> u32;
    #[wasm_bindgen(method, getter)]
    pub(super) fn sheets(this: &DocumentHost) -> JsValue;
    #[wasm_bindgen(method, setter)]
    pub(super) fn set_sheets(this: &DocumentHost, value: &JsValue);
    /// 16-hex `xxh64` of every rule text inserted into the cascade.
    #[wasm_bindgen(method, getter)]
    pub(super) fn rules(this: &DocumentHost) -> Set;
    /// CSP nonce of runtime `<style>` elements: `undefined` until looked up once, then a string
    /// (empty: none).
    #[wasm_bindgen(method, getter, js_name = styleNonce)]
    pub(super) fn style_nonce(this: &DocumentHost) -> Option<String>;
    #[wasm_bindgen(method, setter, js_name = styleNonce)]
    pub(super) fn set_style_nonce(this: &DocumentHost, value: &str);
    #[wasm_bindgen(method, getter, js_name = fallbackStyles)]
    pub(super) fn fallback_styles(this: &DocumentHost) -> js_sys::Object;
    #[wasm_bindgen(method, getter)]
    pub(super) fn surfaces(this: &DocumentHost) -> Array;
    #[wasm_bindgen(method, getter, js_name = focusOwner)]
    pub(super) fn focus_owner(this: &DocumentHost) -> Option<web_sys::Element>;
    #[wasm_bindgen(method, setter, js_name = focusOwner)]
    pub(super) fn set_focus_owner(this: &DocumentHost, value: Option<&web_sys::Element>);
    #[wasm_bindgen(method, getter, js_name = keyListener)]
    pub(super) fn key_listener(this: &DocumentHost) -> JsValue;
    #[wasm_bindgen(method, setter, js_name = keyListener)]
    pub(super) fn set_key_listener(this: &DocumentHost, value: &JsValue);
    #[wasm_bindgen(method, getter)]
    pub(super) fn replay(this: &DocumentHost) -> js_sys::Object;
}

thread_local! {
    static PROTOCOL_MISMATCH_LOGGED: Cell<bool> = const { Cell::new(false) };
}

/// The document's rendezvous record, created on first use by whichever module comes first.
pub(super) fn document_host(doc: &web_sys::Document) -> DocumentHost {
    let host = nve_document_host(doc, DOCUMENT_HOST_PROTOCOL);
    if host.v() != DOCUMENT_HOST_PROTOCOL && !PROTOCOL_MISMATCH_LOGGED.with(|l| l.replace(true)) {
        web_sys::console::error_1(&JsValue::from_str(&format!(
            "[nve] document host protocol v{} already claimed by another module; this module speaks v{DOCUMENT_HOST_PROTOCOL}",
            host.v()
        )));
    }
    host
}

/// Drops `mount_id`'s pre-hydration replay drain (an island unmounted before it hydrated): its
/// capture listeners detach and its queue is discarded.
pub fn discard_replay(doc: &web_sys::Document, mount_id: &str) {
    let replay = document_host(doc).replay();
    let key = JsValue::from_str(mount_id);
    if let Ok(drain) = js_sys::Reflect::get(&replay, &key)
        && let Some(f) = drain.dyn_ref::<Function>()
    {
        let _ = f.call0(&JsValue::NULL);
    }
    let _ = js_sys::Reflect::delete_property(&replay, &key);
}

/// Publishes `bytes` on the document channel `id` (ids follow `nve_interop::channel`): a copy is
/// retained as the channel's latest value and every subscriber, whichever module, gets its own.
pub fn publish_channel(doc: &web_sys::Document, id: u32, bytes: &[u8]) {
    nve_publish(&document_host(doc), id, &js_sys::Uint8Array::from(bytes));
}

/// Callback of a document channel subscription; receives a module-independent byte copy.
pub type ChannelHandler = dyn Fn(js_sys::Uint8Array);

/// Live subscription to a document channel; dropping it unsubscribes.
pub struct ChannelSubscription {
    host: DocumentHost,
    id: u32,
    handler: Closure<ChannelHandler>,
}

impl Drop for ChannelSubscription {
    fn drop(&mut self) {
        nve_unsubscribe(&self.host, self.id, self.handler.as_ref().unchecked_ref());
    }
}

/// Subscribes `handler` to the document channel `id`; it runs at once with the retained value,
/// when one exists, then on every publish. A throwing handler is logged, never propagated.
pub fn subscribe_channel(
    doc: &web_sys::Document,
    id: u32,
    handler: Closure<ChannelHandler>,
) -> ChannelSubscription {
    let host = document_host(doc);
    nve_subscribe(&host, id, handler.as_ref().unchecked_ref());
    ChannelSubscription { host, id, handler }
}

/// True when `el` is inside `root` and no nested `[data-nve-root]` sits between `el` and `root`.
/// Every root listener checks ownership through this helper (or `collect_ancestors`) so a parent
/// surface never handles events targeting a nested surface ([INV:web-surface-event-ownership]).
pub fn owned_target(el: &web_sys::Element, root: &web_sys::Element) -> bool {
    el.closest(super::MOUNT_ROOT_SELECTOR)
        .ok()
        .flatten()
        .is_some_and(|nearest| nearest.is_same_node(Some(root)))
}

/// Resolves DOM `id` strictly within `root`'s owned subtree, skipping nested `[data-nve-root]`
/// surfaces ([INV:web-surface-event-ownership]). Uses O(1) `Document::get_element_by_id` first
/// and falls back to a scoped `querySelectorAll` only when another surface shadows the same `id`.
pub fn find_owned_by_id(root: &web_sys::Element, id: &str) -> Option<web_sys::Element> {
    if id.is_empty() {
        return None;
    }
    if let Some(el) = root.owner_document().and_then(|d| d.get_element_by_id(id))
        && owned_target(&el, root)
    {
        return Some(el);
    }
    let mut sel = String::with_capacity(id.len() + 8);
    sel.push_str("[id=\"");
    for ch in id.chars() {
        if matches!(ch, '"' | '\\') {
            sel.push('\\');
        }
        sel.push(ch);
    }
    sel.push_str("\"]");
    let list = root.query_selector_all(&sel).ok()?;
    for i in 0..list.length() {
        if let Some(el) = list.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            && owned_target(&el, root)
        {
            return Some(el);
        }
    }
    None
}
