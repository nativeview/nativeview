//! `wasm32` side of [`super`]: the `document.__nvHost` rendezvous record and its retained byte
//! channels. The cascade (`super::cascade`) and the key dispatcher (`super::keys`) live on it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use js_sys::{Array, Function, Object, Set};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use super::DOCUMENT_HOST_PROTOCOL;

#[wasm_bindgen(inline_js = "
export function nv_document_host(doc, version) {
  const h = (doc.__nvHost ??= {});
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
  h.caps ??= null;
  return h;
}
export function nv_remove(list, item) {
  const i = list.indexOf(item);
  if (i >= 0) list.splice(i, 1);
}
function nv_channel(h, id) {
  let c = h.channels.get(id);
  if (!c) h.channels.set(id, (c = { last: undefined, subs: new Set() }));
  return c;
}
export function nv_module_tag() {
  return Symbol('nvMod');
}
export function nv_publish(h, id, bytes, originTag) {
  const c = nv_channel(h, id);
  c.last = bytes;
  const n = c.subs.size;
  if (n === 0) return;
  if (n === 1) {
    for (const f of c.subs) {
      if (originTag !== undefined && f.__nvMod === originTag) return;
      try { f(bytes); } catch (e) { console.error(e); }
    }
    return;
  }
  for (const f of [...c.subs]) {
    if (originTag !== undefined && f.__nvMod === originTag) continue;
    try { f(bytes); } catch (e) { console.error(e); }
  }
}
export function nv_subscribe(h, id, f, modTag) {
  if (modTag !== undefined) f.__nvMod = modTag;
  const c = nv_channel(h, id);
  c.subs.add(f);
  if (c.last !== undefined) {
    try { f(c.last); } catch (e) { console.error(e); }
  }
}
export function nv_unsubscribe(h, id, f) {
  nv_channel(h, id).subs.delete(f);
}
")]
extern "C" {
    #[derive(Clone)]
    pub(super) type DocumentHost;

    fn nv_document_host(doc: &web_sys::Document, version: u32) -> DocumentHost;
    pub(super) fn nv_remove(list: &Array, item: &JsValue);
    fn nv_module_tag() -> JsValue;
    fn nv_publish(host: &DocumentHost, id: u32, bytes: &js_sys::Uint8Array, origin_tag: &JsValue);
    fn nv_subscribe(host: &DocumentHost, id: u32, f: &Function, mod_tag: &JsValue);
    fn nv_unsubscribe(host: &DocumentHost, id: u32, f: &Function);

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
    #[wasm_bindgen(method, getter)]
    fn caps(this: &DocumentHost) -> Option<Array>;
    #[wasm_bindgen(method, setter)]
    fn set_caps(this: &DocumentHost, value: &Array);
}

/// Receives the bytes of one message on a channel.
type ByteHandler = Rc<dyn Fn(&[u8])>;

struct LocalSub {
    sub_id: u64,
    doc: web_sys::Document,
    channel_id: u32,
    handler: ByteHandler,
}

thread_local! {
    static PROTOCOL_MISMATCH_LOGGED: Cell<bool> = const { Cell::new(false) };
    static LOCAL_MOD_TAG: RefCell<Option<JsValue>> = const { RefCell::new(None) };
    static NEXT_LOCAL_SUB_ID: Cell<u64> = const { Cell::new(1) };
    static LOCAL_SUBS: RefCell<Vec<LocalSub>> = const { RefCell::new(Vec::new()) };
}

fn local_mod_tag() -> JsValue {
    LOCAL_MOD_TAG.with(|slot| {
        let mut guard = slot.borrow_mut();
        guard.get_or_insert_with(nv_module_tag).clone()
    })
}

fn next_local_sub_id() -> u64 {
    NEXT_LOCAL_SUB_ID.with(|c| {
        let id = c.get();
        c.set(id.wrapping_add(1).max(1));
        id
    })
}

fn copy_js_bytes_and_call(bytes: &js_sys::Uint8Array, handler: &dyn Fn(&[u8])) {
    const STACK_CAP: usize = 256;
    let len = bytes.byte_length() as usize;
    if len <= STACK_CAP {
        let mut stack = [0u8; STACK_CAP];
        if len > 0 {
            bytes.copy_to(&mut stack[..len]);
        }
        handler(&stack[..len]);
    } else {
        let owned = bytes.to_vec();
        handler(&owned);
    }
}

fn dispatch_local_subs(doc: &web_sys::Document, id: u32, bytes: &[u8]) {
    let mut single: Option<ByteHandler> = None;
    let mut many: Vec<ByteHandler> = Vec::new();
    LOCAL_SUBS.with(|subs| {
        for sub in subs.borrow().iter() {
            if sub.channel_id == id && Object::is(doc.as_ref(), sub.doc.as_ref()) {
                if !many.is_empty() {
                    many.push(Rc::clone(&sub.handler));
                } else if let Some(first) = single.take() {
                    many.push(first);
                    many.push(Rc::clone(&sub.handler));
                } else {
                    single = Some(Rc::clone(&sub.handler));
                }
            }
        }
    });
    if let Some(f) = single {
        f(bytes);
    } else {
        for f in many {
            f(bytes);
        }
    }
}

/// The document's rendezvous record, created on first use by whichever module comes first.
pub(super) fn document_host(doc: &web_sys::Document) -> DocumentHost {
    let host = nv_document_host(doc, DOCUMENT_HOST_PROTOCOL);
    if host.v() != DOCUMENT_HOST_PROTOCOL && !PROTOCOL_MISMATCH_LOGGED.with(|l| l.replace(true)) {
        web_sys::console::error_1(&JsValue::from_str(&format!(
            "[nv] document host protocol v{} already claimed by another module; this module speaks v{DOCUMENT_HOST_PROTOCOL}",
            host.v()
        )));
    }
    host
}

/// Capability names another module already probed in this document (`__nvHost.caps`).
pub(crate) fn shared_caps(doc: &web_sys::Document) -> Option<Vec<String>> {
    document_host(doc)
        .caps()
        .map(|names| names.iter().filter_map(|v| v.as_string()).collect())
}

/// Publishes the probed capability `names` on `__nvHost.caps`.
pub(crate) fn publish_caps<'a>(doc: &web_sys::Document, names: impl Iterator<Item = &'a str>) {
    let list: Array = names.map(JsValue::from_str).collect();
    document_host(doc).set_caps(&list);
}

/// Clears `__nvHost.caps` so the next capability probe re-reads the live browser environment.
pub(crate) fn clear_shared_caps(doc: &web_sys::Document) {
    let host = document_host(doc);
    let _ = js_sys::Reflect::delete_property(
        host.unchecked_ref::<js_sys::Object>(),
        &JsValue::from_str("caps"),
    );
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

/// Publishes `bytes` on the document channel `id` (ids follow `nativeview_interop::channel`).
///
/// Same-module subscribers registered via [`subscribe_channel_bytes`] receive `bytes` directly in
/// Rust with zero copies and zero JS round-trip. One read-only `Uint8Array` copy is retained on
/// `document.__nvHost.channels` and shared (without per-subscriber `.slice()`) across external JS
/// or other-module WASM subscribers, which must treat the view as immutable.
pub fn publish_channel(doc: &web_sys::Document, id: u32, bytes: &[u8]) {
    dispatch_local_subs(doc, id, bytes);
    let tag = local_mod_tag();
    nv_publish(&document_host(doc), id, &js_sys::Uint8Array::from(bytes), &tag);
}

/// Callback of a document channel subscription; receives a shared read-only `Uint8Array` view.
pub type ChannelHandler = dyn Fn(js_sys::Uint8Array);

/// Live subscription to a document channel; dropping it unsubscribes.
pub struct ChannelSubscription {
    host: DocumentHost,
    id: u32,
    local_sub_id: Option<u64>,
    handler: Closure<ChannelHandler>,
}

impl Drop for ChannelSubscription {
    fn drop(&mut self) {
        if let Some(sub_id) = self.local_sub_id {
            LOCAL_SUBS.with(|subs| subs.borrow_mut().retain(|s| s.sub_id != sub_id));
        }
        nv_unsubscribe(&self.host, self.id, self.handler.as_ref().unchecked_ref());
    }
}

/// Subscribes `handler` to the document channel `id`; it runs at once with the retained value,
/// when one exists, then on every publish with a shared read-only `Uint8Array` (no per-subscriber
/// `.slice()`). A throwing handler is logged, never propagated.
pub fn subscribe_channel(
    doc: &web_sys::Document,
    id: u32,
    handler: Closure<ChannelHandler>,
) -> ChannelSubscription {
    let host = document_host(doc);
    nv_subscribe(&host, id, handler.as_ref().unchecked_ref(), &JsValue::UNDEFINED);
    ChannelSubscription {
        host,
        id,
        local_sub_id: None,
        handler,
    }
}

/// Subscribes a Rust byte-slice callback to document channel `id`: same-module publishes dispatch
/// directly in Rust (`&[u8]`, zero copies / zero JS bounce), while cross-module publishes copy
/// once into a 256-byte stack buffer (or `Vec<u8>` above 256 bytes) with zero JS `.slice()`.
pub fn subscribe_channel_bytes(
    doc: &web_sys::Document,
    id: u32,
    handler: impl Fn(&[u8]) + 'static,
) -> ChannelSubscription {
    let host = document_host(doc);
    let shared: ByteHandler = Rc::new(handler);
    let sub_id = next_local_sub_id();
    LOCAL_SUBS.with(|subs| {
        subs.borrow_mut().push(LocalSub {
            sub_id,
            doc: doc.clone(),
            channel_id: id,
            handler: Rc::clone(&shared),
        });
    });
    let js_cb = Closure::<ChannelHandler>::new(move |bytes: js_sys::Uint8Array| {
        copy_js_bytes_and_call(&bytes, &*shared);
    });
    let tag = local_mod_tag();
    nv_subscribe(&host, id, js_cb.as_ref().unchecked_ref(), &tag);
    ChannelSubscription {
        host,
        id,
        local_sub_id: Some(sub_id),
        handler: js_cb,
    }
}

/// True when `el` is inside `root` and no nested `[data-nv-root]` sits between `el` and `root`.
/// Every root listener checks ownership through this helper (or `collect_ancestors`) so a parent
/// surface never handles events targeting a nested surface ([INV:web-surface-event-ownership]).
pub fn owned_target(el: &web_sys::Element, root: &web_sys::Element) -> bool {
    el.closest(super::MOUNT_ROOT_SELECTOR)
        .ok()
        .flatten()
        .is_some_and(|nearest| nearest.is_same_node(Some(root)))
}

/// Resolves DOM `id` strictly within `root`'s owned subtree, skipping nested `[data-nv-root]`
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
