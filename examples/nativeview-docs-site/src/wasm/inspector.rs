//! Lazy Browser Visual Layout Inspector (`nativeview-inspector-web`) split into the
//! `docs_inspector` chunk so Primary never links `nativeview-inspector-web` until the user
//! toggles **Layout inspector** or presses `F12` / `Cmd|Ctrl+Shift+I`.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use nativeview_backend_web::WebBackend;
use nativeview_store::NodeStore;
use nativeview_view::{SPLIT_HOST_FN, SPLIT_HOST_OBJECT, is_wasm_chunk_loaded, mark_split_chunk_loaded};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::JsValue;

use super::{DocsWebSession, REPAINT_SESSION, schedule_session_repaint, schedule_session_retry};
use crate::host::{DocsHost, LAYOUT_INSPECTOR_FLAGS};

const INSPECTOR_CHUNK_ID: &str = "docs_inspector";

thread_local! {
    static REQUESTED: Cell<Option<bool>> = const { Cell::new(None) };
    static LOADING: Cell<bool> = const { Cell::new(false) };
    static CLOSE_WIRED: Cell<bool> = const { Cell::new(false) };
    static SHORTCUT_LISTENER: RefCell<Option<ShortcutGuard>> = const { RefCell::new(None) };
}

struct ShortcutGuard {
    window: web_sys::Window,
    listener: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
}

impl Drop for ShortcutGuard {
    fn drop(&mut self) {
        let _ = self.window.remove_event_listener_with_callback_and_bool(
            "keydown",
            self.listener.as_ref().unchecked_ref(),
            true,
        );
    }
}

/// Split-chunk root isolated into `chunk_docs_inspector.<h>.wasm` by `wasm-split`.
#[inline(never)]
#[unsafe(export_name = "__nv_split_docs_inspector")]
pub(super) fn __nv_split_docs_inspector(
    backend: &mut WebBackend,
    store: &NodeStore,
    host: &Rc<DocsHost>,
    session: &Weak<RefCell<DocsWebSession>>,
    open: bool,
) {
    use nativeview_inspector_web::{InspectorFlags, WebBackendInspectorExt};
    if !CLOSE_WIRED.with(Cell::get) {
        let close_host = Rc::clone(host);
        let close_weak = session.clone();
        backend.set_inspector_on_close(Some(Rc::new(move || {
            set_open(&close_host, &close_weak, false);
        })));
        CLOSE_WIRED.with(|c| c.set(true));
    }
    let flags = if open {
        LAYOUT_INSPECTOR_FLAGS
    } else {
        InspectorFlags::NONE
    };
    backend.set_inspector_flags_with_store(store, flags);
}

/// Shows or hides the overlay on the next tick, lazily loading `docs_inspector` on first open.
pub(crate) fn request(open: bool) {
    if !open && !is_wasm_chunk_loaded(INSPECTOR_CHUNK_ID) {
        return;
    }
    REQUESTED.with(|r| r.set(Some(open)));
    REPAINT_SESSION.with(|slot| schedule_session_retry(slot.borrow().clone(), apply));
}

fn load_inspector_chunk_then_apply(session: Weak<RefCell<DocsWebSession>>) {
    if LOADING.with(Cell::get) {
        return;
    }
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Ok(host) = js_sys::Reflect::get(&doc, &JsValue::from_str(SPLIT_HOST_OBJECT)) else {
        return;
    };
    let Ok(load_fn) = js_sys::Reflect::get(&host, &JsValue::from_str(SPLIT_HOST_FN)) else {
        return;
    };
    let Ok(load_fn) = load_fn.dyn_into::<js_sys::Function>() else {
        // Non-split bundle: invoke directly.
        mark_split_chunk_loaded(INSPECTOR_CHUNK_ID);
        schedule_session_retry(session, apply);
        return;
    };
    let Ok(promise_val) = load_fn.call1(&host, &JsValue::from_str(INSPECTOR_CHUNK_ID)) else {
        return;
    };
    let Ok(promise) = promise_val.dyn_into::<js_sys::Promise>() else {
        mark_split_chunk_loaded(INSPECTOR_CHUNK_ID);
        schedule_session_retry(session, apply);
        return;
    };
    LOADING.with(|l| l.set(true));
    let on_ok = Closure::once_into_js(move |_: JsValue| {
        LOADING.with(|l| l.set(false));
        mark_split_chunk_loaded(INSPECTOR_CHUNK_ID);
        schedule_session_retry(session, apply);
    });
    let on_err = Closure::once_into_js(move |err: JsValue| {
        LOADING.with(|l| l.set(false));
        web_sys::console::warn_1(&JsValue::from_str(&format!(
            "[nativeview-docs-site inspector] chunk load failed: {err:?}"
        )));
    });
    if let Ok(then_val) = js_sys::Reflect::get(&promise, &JsValue::from_str("then"))
        && let Ok(then_fn) = then_val.dyn_into::<js_sys::Function>()
    {
        let _ = then_fn.call2(&promise, &on_ok, &on_err);
    }
}

fn apply(session: Weak<RefCell<DocsWebSession>>) {
    if !is_wasm_chunk_loaded(INSPECTOR_CHUNK_ID) {
        if REQUESTED.with(Cell::get) == Some(true) {
            load_inspector_chunk_then_apply(session);
        }
        return;
    }
    let Some(strong) = session.upgrade() else {
        return;
    };
    let Ok(mut guard) = strong.try_borrow_mut() else {
        schedule_session_retry(session, apply);
        return;
    };
    let Some(open) = REQUESTED.with(Cell::take) else {
        return;
    };
    let host = Rc::clone(&guard.host);
    let weak = guard.self_weak.clone();
    let DocsWebSession { app, backend, .. } = &mut *guard;
    __nv_split_docs_inspector(backend, app.surface().store(), &host, &weak, open);
}

/// Writes `open` into the docs state and repaints, which runs the hook.
fn set_open(host: &DocsHost, session: &Weak<RefCell<DocsWebSession>>, open: bool) {
    let _ = host
        .state_handle()
        .write_with(|s| s.set_inspector_open(open));
    schedule_session_repaint(session.clone());
}

/// Installs a lightweight `F12` / `Cmd|Ctrl+Shift+I` keyboard listener without importing
/// `nativeview-inspector-web` into the Primary WASM binary.
pub(super) fn install(
    session: &Rc<RefCell<DocsWebSession>>,
    window: &web_sys::Window,
    _mount_root: &web_sys::Element,
) {
    let host = Rc::clone(&session.borrow().host);
    let weak = Rc::downgrade(session);
    let listener = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(
        move |ev: web_sys::KeyboardEvent| {
            let key = ev.key();
            let is_f12 = key == "F12" && !ev.ctrl_key() && !ev.meta_key() && !ev.alt_key();
            let is_chord = (ev.meta_key() || ev.ctrl_key())
                && ev.shift_key()
                && !ev.alt_key()
                && (key == "I" || key == "i");
            if is_f12 || is_chord {
                ev.prevent_default();
                let open = !host
                    .state_handle()
                    .read_with(|s| s.inspector_open)
                    .unwrap_or(false);
                set_open(&host, &weak, open);
            }
        },
    );
    let _ = window.add_event_listener_with_callback_and_bool(
        "keydown",
        listener.as_ref().unchecked_ref(),
        true,
    );
    SHORTCUT_LISTENER.with(|slot| {
        *slot.borrow_mut() = Some(ShortcutGuard {
            window: window.clone(),
            listener,
        });
    });
}
