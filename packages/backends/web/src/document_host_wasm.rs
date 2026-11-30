//! `wasm32` side of [`super`]: the `document.__nveHost` rendezvous record, the shared stylesheet
//! cascade, and the single child-first `keydown` dispatcher.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use js_sys::{Array, Function, Set};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use super::{
    DOCUMENT_HOST_PROTOCOL, KEY_CONSUMED, KEY_UNCONSUMED_PREVENT_ESCAPE, MAX_ROUTED_SURFACES,
    MOUNT_ROOT_SELECTOR,
};
use crate::css::NVE_BASE_RESET_CSS;
use crate::events::{target_to_element, DomListenerGuard};
use crate::stylesheet::STATE_TIER_COUNT;

/// Base + structural + media + state tiers, in cascade order.
const SHEET_COUNT: usize = 3 + STATE_TIER_COUNT;
const FALLBACK_TIERS: [&str; SHEET_COUNT] = [
    "base", "structural", "media", "state-0", "state-1", "state-2", "state-3", "state-4",
];

#[wasm_bindgen(inline_js = "
export function nve_document_host(doc, version) {
  const h = (doc.__nveHost ??= {});
  h.v ??= version;
  h.sheets ??= null;
  h.rules ??= new Set();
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
    try { f(bytes); } catch (e) { console.error(e); }
  }
}
export function nve_subscribe(h, id, f) {
  const c = nve_channel(h, id);
  c.subs.add(f);
  if (c.last !== undefined) f(c.last);
}
export function nve_unsubscribe(h, id, f) {
  nve_channel(h, id).subs.delete(f);
}
export function nve_adopt_sheets(doc, sheets) {
  try {
    if (!('adoptedStyleSheets' in doc)) return false;
    doc.adoptedStyleSheets = [...Array.from(doc.adoptedStyleSheets), ...sheets];
    return true;
  } catch (_) {
    return false;
  }
}
export function nve_insert_rule(sheet, cssText) {
  try { sheet.insertRule(cssText, sheet.cssRules.length); } catch (_) {}
}
export function nve_key_surface(root, key) {
  return { root, key, parent: -1 };
}
export function nve_rebuild_surface_parents(list) {
  const n = list.length;
  for (let i = 0; i < n; i++) {
    let p = -1;
    const child = list[i].root;
    for (let j = 0; j < n; j++) {
      if (j === i) continue;
      const cand = list[j].root;
      if (!cand.contains(child)) continue;
      if (p < 0 || list[p].root.contains(cand)) p = j;
    }
    list[i].parent = p;
  }
}
")]
extern "C" {
    #[derive(Clone)]
    type DocumentHost;
    type KeySurface;

    fn nve_document_host(doc: &web_sys::Document, version: u32) -> DocumentHost;
    fn nve_adopt_sheets(doc: &web_sys::Document, sheets: &Array) -> bool;
    fn nve_insert_rule(sheet: &web_sys::CssStyleSheet, css_text: &str);
    fn nve_key_surface(root: &web_sys::Element, key: &Function) -> KeySurface;
    fn nve_rebuild_surface_parents(list: &Array);
    fn nve_remove(list: &Array, item: &JsValue);
    fn nve_publish(host: &DocumentHost, id: u32, bytes: &js_sys::Uint8Array);
    fn nve_subscribe(host: &DocumentHost, id: u32, f: &Function);
    fn nve_unsubscribe(host: &DocumentHost, id: u32, f: &Function);

    #[wasm_bindgen(method, getter)]
    fn v(this: &DocumentHost) -> u32;
    #[wasm_bindgen(method, getter)]
    fn sheets(this: &DocumentHost) -> JsValue;
    #[wasm_bindgen(method, setter)]
    fn set_sheets(this: &DocumentHost, value: &JsValue);
    #[wasm_bindgen(method, getter)]
    fn rules(this: &DocumentHost) -> Set;
    #[wasm_bindgen(method, getter)]
    fn surfaces(this: &DocumentHost) -> Array;
    #[wasm_bindgen(method, getter, js_name = focusOwner)]
    fn focus_owner(this: &DocumentHost) -> Option<web_sys::Element>;
    #[wasm_bindgen(method, setter, js_name = focusOwner)]
    fn set_focus_owner(this: &DocumentHost, value: Option<&web_sys::Element>);
    #[wasm_bindgen(method, getter, js_name = keyListener)]
    fn key_listener(this: &DocumentHost) -> JsValue;
    #[wasm_bindgen(method, setter, js_name = keyListener)]
    fn set_key_listener(this: &DocumentHost, value: &JsValue);

    #[wasm_bindgen(method, getter)]
    fn root(this: &KeySurface) -> web_sys::Element;
    #[wasm_bindgen(method, getter)]
    fn key(this: &KeySurface) -> Function;
    #[wasm_bindgen(method, getter)]
    fn parent(this: &KeySurface) -> i32;
}

thread_local! {
    static PROTOCOL_MISMATCH_LOGGED: Cell<bool> = const { Cell::new(false) };
    // Local hash mirror of rules already flushed to `document.__nveHost.rules` so repeated flushes
    // skip crossing the JS boundary on hits (append-only, matching the never-shrinking cascade).
    static LOCAL_SEEN_RULES: RefCell<HashSet<u64>> = RefCell::new(HashSet::new());
}

fn document_host(doc: &web_sys::Document) -> DocumentHost {
    let host = nve_document_host(doc, DOCUMENT_HOST_PROTOCOL);
    if host.v() != DOCUMENT_HOST_PROTOCOL && !PROTOCOL_MISMATCH_LOGGED.with(|l| l.replace(true)) {
        web_sys::console::error_1(&JsValue::from_str(&format!(
            "[nve] document host protocol v{} already claimed by another module; this module speaks v{DOCUMENT_HOST_PROTOCOL}",
            host.v()
        )));
    }
    host
}

/// Inserts compiled rules into the document's single NVE cascade, mounting it on first use
/// (constructable `adoptedStyleSheets`, else `<style data-nve-tier>` fallback). Every rule text
/// is inserted at most once per document, whichever surface or module compiled it.
pub(crate) fn flush_document_styles(doc: &web_sys::Document, tiers: [&[String]; SHEET_COUNT - 1]) {
    let host = document_host(doc);
    let mut sheets = host.sheets();
    if sheets.is_null() || sheets.is_undefined() {
        sheets = mount_cascade(doc);
        host.set_sheets(&sheets);
    }
    let seen = host.rules();
    let adopted = sheets.dyn_ref::<Array>();
    for (i, rules) in tiers.iter().enumerate() {
        let tier = i + 1;
        let fresh = rules.iter().filter(|rule| {
            let hash = nve_abi::xxh64(rule.as_bytes(), 0);
            let new_local = LOCAL_SEEN_RULES.with(|local| local.borrow_mut().insert(hash));
            if !new_local {
                return false;
            }
            let key = JsValue::from_str(rule);
            !seen.has(&key) && {
                seen.add(&key);
                true
            }
        });
        match adopted {
            Some(list) => {
                let sheet: web_sys::CssStyleSheet = list.get(tier as u32).unchecked_into();
                for rule in fresh {
                    nve_insert_rule(&sheet, rule);
                }
            }
            None => append_fallback_rules(doc, FALLBACK_TIERS[tier], fresh),
        }
    }
}

/// Mounts the cascade: an `Array` of [`SHEET_COUNT`] adopted sheets, or `false` for the
/// `<style>` fallback. An SSR/snapshot page already ships `<style data-nve-base>` before
/// `<style data-nve-ssr>`; the adopted base stays empty then, because adopted sheets cascade after
/// every `<style>` and would override equal-specificity SSR structural rules.
fn mount_cascade(doc: &web_sys::Document) -> JsValue {
    let has = |sel: &str| doc.query_selector(sel).ok().flatten();
    let dom_ssr = has("style[data-nve-ssr]");
    if has("style[data-nve-base]").is_none()
        && let Some(ssr) = dom_ssr.as_ref()
        && let (Some(base), Some(parent)) = (create_style_el(doc), ssr.parent_node())
    {
        let _ = base.set_attribute("data-nve-base", "");
        base.set_text_content(Some(NVE_BASE_RESET_CSS));
        let _ = parent.insert_before(&base, Some(ssr));
    }
    let fresh_page = has("style[data-nve-base]").is_none() && dom_ssr.is_none();
    let list = Array::new();
    for i in 0..SHEET_COUNT {
        let Ok(sheet) = web_sys::CssStyleSheet::new() else {
            return mount_fallback_base(doc);
        };
        if i == 0 && fresh_page {
            let _ = sheet.replace_sync(NVE_BASE_RESET_CSS);
        }
        list.push(&sheet);
    }
    if nve_adopt_sheets(doc, &list) {
        list.into()
    } else {
        mount_fallback_base(doc)
    }
}

fn mount_fallback_base(doc: &web_sys::Document) -> JsValue {
    if doc.query_selector("style[data-nve-base]").ok().flatten().is_none()
        && let Ok(Some(head)) = doc.query_selector("head")
        && let Some(el) = create_style_el(doc)
    {
        let _ = el.set_attribute("data-nve-base", "");
        let _ = el.set_attribute("data-nve-tier", "base");
        el.set_text_content(Some(NVE_BASE_RESET_CSS));
        match doc.query_selector("style[data-nve-ssr]").ok().flatten() {
            Some(ssr) => {
                if let Some(parent) = ssr.parent_node() {
                    let _ = parent.insert_before(&el, Some(&ssr));
                }
            }
            None => {
                let _ = head.append_child(&el);
            }
        }
    }
    JsValue::FALSE
}

/// Creates a runtime `<style>` carrying the SSR page's CSP nonce (read from the server-emitted
/// `<style data-nve-base nonce>` through the `nonce` IDL property: browsers hide the attribute).
fn create_style_el(doc: &web_sys::Document) -> Option<web_sys::Element> {
    let el = doc.create_element("style").ok()?;
    let nonce = doc
        .query_selector("style[data-nve-base][nonce]")
        .ok()
        .flatten()
        .and_then(|s| s.dyn_into::<web_sys::HtmlElement>().ok())
        .map(|s| s.nonce())
        .filter(|n| !n.is_empty());
    if let Some(nonce) = nonce {
        let _ = el.set_attribute("nonce", &nonce);
    }
    Some(el)
}

fn append_fallback_rules<'a>(
    doc: &web_sys::Document,
    tier: &str,
    rules: impl Iterator<Item = &'a String>,
) {
    let mut rules = rules.peekable();
    if rules.peek().is_none() {
        return;
    }
    let selector = format!("style[data-nve-tier=\"{tier}\"]");
    let el = match doc.query_selector(&selector).ok().flatten() {
        Some(existing) => existing,
        None => {
            let (Ok(Some(head)), Some(created)) = (doc.query_selector("head"), create_style_el(doc))
            else {
                return;
            };
            let _ = created.set_attribute("data-nve-tier", tier);
            let _ = head.append_child(&created);
            created
        }
    };
    let mut text = el.text_content().unwrap_or_default();
    for rule in rules {
        text.push_str(rule);
    }
    el.set_text_content(Some(&text));
}

/// Per-surface key handler: `(event, target, bubbled) -> disposition` (`KEY_UNCONSUMED`,
/// `KEY_CONSUMED`, or `KEY_UNCONSUMED_PREVENT_ESCAPE`). `target` is the key target inside this
/// surface, the nested surface's host element when `bubbled`, or `None` for a key aimed at `<body>`.
pub(crate) type KeyHandler = dyn Fn(web_sys::KeyboardEvent, JsValue, bool) -> u8;

/// Registration of one surface with its document's key dispatcher; dropping it unregisters.
pub(crate) struct KeySurfaceRegistration {
    host: DocumentHost,
    root: web_sys::Element,
    entry: KeySurface,
    _handler: Closure<KeyHandler>,
    _focus: DomListenerGuard,
}

impl Drop for KeySurfaceRegistration {
    fn drop(&mut self) {
        let surfaces = self.host.surfaces();
        nve_remove(&surfaces, &self.entry);
        nve_rebuild_surface_parents(&surfaces);
        if self.host.focus_owner().is_some_and(|o| o.is_same_node(Some(&self.root))) {
            self.host.set_focus_owner(None);
        }
    }
}

/// Registers `root`'s key `handler` with its document's dispatcher, installing the dispatcher on
/// first use. Focus entering `root` makes it the owner of keys aimed at `<body>` only when the
/// focused target is directly owned by `root` (not inside a nested island).
pub(crate) fn register_key_surface(
    root: &web_sys::Element,
    handler: Closure<KeyHandler>,
) -> Option<KeySurfaceRegistration> {
    let doc = root.owner_document()?;
    let host = document_host(&doc);
    ensure_dispatcher(&doc, &host);
    let entry = nve_key_surface(root, handler.as_ref().unchecked_ref());
    let surfaces = host.surfaces();
    surfaces.push(&entry);
    nve_rebuild_surface_parents(&surfaces);
    if host.focus_owner().is_none_or(|o| !o.is_connected()) {
        host.set_focus_owner(Some(root));
    }
    let focus_host = host.clone();
    let focus_root = root.clone();
    let on_focus = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
        if target_to_element(ev.target())
            .is_some_and(|el| crate::events::owned_target(&el, &focus_root))
        {
            focus_host.set_focus_owner(Some(&focus_root));
        }
    });
    let focus = DomListenerGuard::attach(root.clone().into(), "focusin", false, on_focus);
    Some(KeySurfaceRegistration {
        host,
        root: root.clone(),
        entry,
        _handler: handler,
        _focus: focus,
    })
}

/// Publishes `bytes` on the document channel `id` (ids follow `nve_interop::channel`): a copy is
/// retained as the channel's latest value and handed to every subscriber, whichever module.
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
/// when one exists, then on every publish.
pub fn subscribe_channel(
    doc: &web_sys::Document,
    id: u32,
    handler: Closure<ChannelHandler>,
) -> ChannelSubscription {
    let host = document_host(doc);
    nve_subscribe(&host, id, handler.as_ref().unchecked_ref());
    ChannelSubscription { host, id, handler }
}

/// Installs the document's single `window` `keydown` dispatcher. It lives as long as the page:
/// whichever module installs it, every module's surfaces register into the same record.
fn ensure_dispatcher(doc: &web_sys::Document, host: &DocumentHost) {
    if host.key_listener().is_truthy() {
        return;
    }
    let Some(win) = doc.default_view() else {
        return;
    };
    let dispatcher_host = host.clone();
    let cb = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
        if let Ok(ke) = ev.dyn_into::<web_sys::KeyboardEvent>() {
            dispatch_key(&dispatcher_host, &ke);
        }
    });
    let f: &Function = cb.as_ref().unchecked_ref();
    let _ = win.add_event_listener_with_callback("keydown", f);
    host.set_key_listener(f);
    cb.forget();
}

fn dispatch_key(host: &DocumentHost, ev: &web_sys::KeyboardEvent) {
    let surfaces = host.surfaces();
    let n = (surfaces.length() as usize).min(MAX_ROUTED_SURFACES);
    if n == 0 {
        return;
    }
    let target = target_to_element(ev.target());
    let document_level = target.as_ref().is_none_or(|t| {
        let tag = t.tag_name();
        tag.eq_ignore_ascii_case("BODY") || tag.eq_ignore_ascii_case("HTML")
    });
    let start_idx = if document_level {
        host.focus_owner()
            .filter(|owner| owner.is_connected())
            .and_then(|owner| {
                (0..n).find(|&i| {
                    let s: KeySurface = surfaces.get(i as u32).unchecked_into();
                    s.root().is_same_node(Some(&owner))
                })
            })
            .or(Some(0))
    } else {
        target
            .as_ref()
            .and_then(|t| t.closest(MOUNT_ROOT_SELECTOR).ok().flatten())
            .and_then(|nearest| {
                (0..n).find(|&i| {
                    let s: KeySurface = surfaces.get(i as u32).unchecked_into();
                    s.root().is_same_node(Some(&nearest))
                })
            })
    };
    let Some(mut cur) = start_idx else {
        return;
    };
    let mut prev_root: Option<web_sys::Element> = None;
    let mut escape_prevent_default = false;
    for hop in 0..MAX_ROUTED_SURFACES {
        let entry: KeySurface = surfaces.get(cur as u32).unchecked_into();
        let routed_target: JsValue = match hop {
            0 if document_level => JsValue::NULL,
            0 => target.clone().map_or(JsValue::NULL, Into::into),
            _ => prev_root
                .as_ref()
                .and_then(|r| r.parent_element())
                .map_or(JsValue::NULL, Into::into),
        };
        let disp = entry
            .key()
            .call3(&entry, ev, &routed_target, &JsValue::from_bool(hop > 0))
            .ok()
            .and_then(|v| v.as_f64())
            .map_or(0u8, |v| v as u8);
        if disp == KEY_CONSUMED {
            return;
        }
        if disp == KEY_UNCONSUMED_PREVENT_ESCAPE {
            escape_prevent_default = true;
        }
        let next = entry.parent();
        if next < 0 || (next as usize) >= n {
            break;
        }
        prev_root = Some(entry.root());
        cur = next as usize;
    }
    if escape_prevent_default {
        ev.prevent_default();
    }
}
