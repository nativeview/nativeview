//! The document's single child-first `keydown` dispatcher ([`super`]): one `window` listener,
//! installed by whichever module registers a surface first, routing every key through
//! [`super::plan_key_route`] over the registered surfaces of `document.__nvHost.surfaces`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use js_sys::{Array, Function};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use super::wasm::{document_host, nv_remove, DocumentHost};
use super::{plan_key_route, KEY_CONSUMED};
use crate::events::{owned_target, target_to_element, DomListenerGuard};

#[wasm_bindgen(inline_js = "
export function nv_key_surface(root, key) {
  return { root, key };
}
")]
extern "C" {
    type KeySurface;

    fn nv_key_surface(root: &web_sys::Element, key: &Function) -> KeySurface;

    #[wasm_bindgen(method, getter)]
    fn root(this: &KeySurface) -> web_sys::Element;
    #[wasm_bindgen(method, getter)]
    fn key(this: &KeySurface) -> Function;
}

/// Per-surface key handler: `(event, target, bubbled) -> disposition` (`KEY_UNCONSUMED` or
/// `KEY_CONSUMED`). `target` is the key target inside this surface, the nested surface's host
/// element when `bubbled`, or `None` for a key aimed at `<body>` or outside the surface.
pub(crate) type KeyHandler = dyn Fn(web_sys::KeyboardEvent, JsValue, bool) -> u8;

thread_local! {
    /// Closures unregistered synchronously from inside their own `keydown` callback: kept alive
    /// until the active handler returns so `wasm-bindgen` never frees a live frame's closure.
    static DEFERRED_KEY_CLOSURES: RefCell<Vec<Closure<KeyHandler>>> = const { RefCell::new(Vec::new()) };
}

struct RunningGuard(Rc<Cell<u32>>);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        let next = self.0.get().saturating_sub(1);
        self.0.set(next);
        if next == 0 {
            DEFERRED_KEY_CLOSURES.with(|slot| slot.borrow_mut().clear());
        }
    }
}

/// Registration of one surface with its document's key dispatcher; dropping it unregisters.
pub(crate) struct KeySurfaceRegistration {
    host: DocumentHost,
    root: web_sys::Element,
    entry: KeySurface,
    running: Rc<Cell<u32>>,
    handler: Option<Closure<KeyHandler>>,
    _focus: DomListenerGuard,
}

impl Drop for KeySurfaceRegistration {
    fn drop(&mut self) {
        nv_remove(&self.host.surfaces(), &self.entry);
        if self.host.focus_owner().is_some_and(|o| o.is_same_node(Some(&self.root))) {
            self.host.set_focus_owner(None);
        }
        if self.running.get() > 0
            && let Some(cb) = self.handler.take()
        {
            DEFERRED_KEY_CLOSURES.with(|slot| slot.borrow_mut().push(cb));
        }
    }
}

/// Registers `root`'s key `handler` with its document's dispatcher, installing the dispatcher on
/// first use. Focus entering `root` makes it the owner of keys aimed at `<body>` only when the
/// focused target is directly owned by `root` (not inside a nested island).
pub(crate) fn register_key_surface(
    root: &web_sys::Element,
    handler: impl Fn(web_sys::KeyboardEvent, JsValue, bool) -> u8 + 'static,
) -> Option<KeySurfaceRegistration> {
    let doc = root.owner_document()?;
    let host = document_host(&doc);
    ensure_dispatcher(&doc, &host);
    let running = Rc::new(Cell::new(0u32));
    let running_cb = Rc::clone(&running);
    let wrapped = Closure::<KeyHandler>::new(move |ev, target, bubbled| {
        running_cb.set(running_cb.get().saturating_add(1));
        let _guard = RunningGuard(Rc::clone(&running_cb));
        handler(ev, target, bubbled)
    });
    let entry = nv_key_surface(root, wrapped.as_ref().unchecked_ref());
    host.surfaces().push(&entry);
    let focus_host = host.clone();
    let focus_root = root.clone();
    let on_focus = Closure::<dyn Fn(web_sys::Event)>::new(move |ev: web_sys::Event| {
        if target_to_element(ev.target()).is_some_and(|el| owned_target(&el, &focus_root)) {
            focus_host.set_focus_owner(Some(&focus_root));
        }
    });
    let focus = DomListenerGuard::attach(root.clone().into(), "focusin", false, on_focus);
    Some(KeySurfaceRegistration {
        host,
        root: root.clone(),
        entry,
        running,
        handler: Some(wrapped),
        _focus: focus,
    })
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

/// Returns `true` when `root` should receive a document-level key event (`keyup`) targeting `target`,
/// reusing the exact same surface containment + `focus_owner` routing as `keydown` (`plan_key_route`)
/// so unfocused `document.body` releases reach only the active surface and foreign surfaces never leak.
pub(crate) fn is_surface_key_recipient(
    root: &web_sys::Element,
    target: Option<&web_sys::Element>,
) -> bool {
    if target.is_some_and(|t| owned_target(t, root)) {
        return true;
    }
    let Some(doc) = root.owner_document() else {
        return false;
    };
    let host = document_host(&doc);
    let surfaces = host.surfaces();
    let n = surfaces.length() as usize;
    if n == 0 {
        return target.is_none_or(|t| t.closest(super::MOUNT_ROOT_SELECTOR).ok().flatten().is_none());
    }
    let roots: Vec<web_sys::Element> = (0..n)
        .map(|i| surfaces.get(i as u32).unchecked_into::<KeySurface>().root())
        .collect();
    let Some(self_idx) = roots.iter().position(|r| r.is_same_node(Some(root))) else {
        return false;
    };
    let fallback = host
        .focus_owner()
        .filter(|owner| owner.is_connected())
        .and_then(|owner| roots.iter().position(|r| r.is_same_node(Some(&owner))));
    let mut route = Vec::with_capacity(n.min(4));
    plan_key_route(
        n,
        |i| target.is_some_and(|t| roots[i].contains(Some(t))),
        fallback,
        |a, b| a != b && roots[a].contains(Some(&roots[b])),
        &mut route,
    );
    // Include both the focused surface and any enclosing ancestor surfaces in `route` (matching
    // `keydown` propagation so outer surfaces never stick held modifiers), excluding sibling/foreign roots.
    route.contains(&self_idx)
}

/// Routes one key child-first. The route's entries are snapshotted before any handler runs, so a
/// handler that mounts or unmounts a surface (an island resetting itself) neither shifts the
/// remaining hops nor reaches a dropped handler: an entry unregistered mid-route is skipped, and
/// the running handler's closure stays alive through its JS entry until it returns.
fn dispatch_key(host: &DocumentHost, ev: &web_sys::KeyboardEvent) {
    let surfaces = host.surfaces();
    let n = surfaces.length() as usize;
    if n == 0 {
        return;
    }
    let roots: Vec<web_sys::Element> = (0..n)
        .map(|i| surfaces.get(i as u32).unchecked_into::<KeySurface>().root())
        .collect();
    let target = target_to_element(ev.target());
    let fallback = host
        .focus_owner()
        .filter(|owner| owner.is_connected())
        .and_then(|owner| roots.iter().position(|r| r.is_same_node(Some(&owner))));
    let mut route = Vec::with_capacity(n.min(4));
    plan_key_route(
        n,
        |i| target.as_ref().is_some_and(|t| roots[i].contains(Some(t))),
        fallback,
        |a, b| a != b && roots[a].contains(Some(&roots[b])),
        &mut route,
    );
    let hops: Array = route.iter().map(|&i| surfaces.get(i as u32)).collect();
    let mut prev_root: Option<web_sys::Element> = None;
    for hop in 0..hops.length() {
        let entry: KeySurface = hops.get(hop).unchecked_into();
        if surfaces.index_of(&entry, 0) < 0 {
            // Unregistered by an earlier hop: its handler is gone; keep bubbling through roots.
            prev_root = Some(entry.root());
            continue;
        }
        let root = entry.root();
        let routed_target: JsValue = match prev_root.as_ref() {
            None => target
                .as_ref()
                .filter(|t| root.contains(Some(*t)))
                .map_or(JsValue::NULL, |t| t.clone().into()),
            Some(inner) => inner.parent_element().map_or(JsValue::NULL, Into::into),
        };
        let disp = entry
            .key()
            .call3(&entry, ev, &routed_target, &JsValue::from_bool(prev_root.is_some()))
            .ok()
            .and_then(|v| v.as_f64())
            .map_or(0u8, |v| v as u8);
        if disp == KEY_CONSUMED {
            return;
        }
        prev_root = Some(root);
    }
}
