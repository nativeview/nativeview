//! Browser `wasm32` 0ms snapshot persistence lifecycle: persisted state restore on boot,
//! debounced commit writes (200ms), and immediate flush on `visibilitychange` (hidden) and
//! `pagehide`.

#[cfg(any(feature = "ssr", feature = "hydrate"))]
use std::cell::{Cell, RefCell};
#[cfg(not(any(feature = "ssr", feature = "hydrate")))]
use std::cell::RefCell;
#[cfg(any(feature = "ssr", feature = "hydrate"))]
use std::rc::{Rc, Weak};
#[cfg(not(any(feature = "ssr", feature = "hydrate")))]
use std::rc::Rc;

#[cfg(any(feature = "ssr", feature = "hydrate"))]
use nativeview_backend_web::{query_has_reset_param, WebSnapshotStore};
#[cfg(any(feature = "ssr", feature = "hydrate"))]
use wasm_bindgen::closure::Closure;
#[cfg(any(feature = "ssr", feature = "hydrate"))]
use wasm_bindgen::JsCast;

use crate::session::WebAppSession;

#[cfg(any(feature = "ssr", feature = "hydrate"))]
const SNAPSHOT_DEBOUNCE_MS: i32 = 200;

#[cfg(any(feature = "ssr", feature = "hydrate"))]
type DebounceCallbackSlot = Rc<RefCell<Option<Closure<dyn FnMut()>>>>;

/// The query of the page address with its `?`, or an empty text.
pub fn window_search(window: &web_sys::Window) -> String {
    window.location().search().unwrap_or_default()
}

/// Whether the page address asks for a start without saved state (`?reset=1`).
pub fn query_has_reset(window: &web_sys::Window) -> bool {
    #[cfg(any(feature = "ssr", feature = "hydrate"))]
    {
        query_has_reset_param(&window_search(window))
    }
    #[cfg(not(any(feature = "ssr", feature = "hydrate")))]
    {
        let search = window_search(window);
        let trimmed = search.trim_start_matches('?');
        trimmed.split('&').any(|pair| {
            pair.split_once('=')
                .is_some_and(|(k, v)| k == "reset" && (v == "1" || v == "true"))
        })
    }
}

/// Whether the page address asks for the demo of server rendering (`?ssr=1`).
pub fn query_has_ssr_demo(window: &web_sys::Window) -> bool {
    let search = window_search(window);
    let trimmed = search.trim_start_matches('?');
    trimmed.split('&').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(k, v)| k == "ssr" && (v == "1" || v == "true"))
    })
}

/// Whether the page address names a sync server (`?sync=…` or `?wt=…`).
pub fn query_has_sync(window: &web_sys::Window) -> bool {
    let search = window_search(window);
    let trimmed = search.trim_start_matches('?');
    trimmed.split('&').any(|pair| {
        pair.split_once('=')
            .is_some_and(|(k, v)| (k == "sync" || k == "wt") && !v.trim().is_empty())
    })
}

/// The state that an earlier visit left. `is_reset` removes it instead.
#[cfg(any(feature = "ssr", feature = "hydrate"))]
pub fn load_persisted_state(
    app_slug: &str,
    schema_version: u32,
    is_reset: bool,
) -> Option<Vec<u8>> {
    let mut store = WebSnapshotStore::browser(app_slug, schema_version)?;
    if is_reset {
        store.clear();
        return None;
    }
    store.load_state()
}

/// Returns `None` when neither `feature = "ssr"` nor `feature = "hydrate"` is enabled.
#[cfg(not(any(feature = "ssr", feature = "hydrate")))]
pub fn load_persisted_state(
    _app_slug: &str,
    _schema_version: u32,
    _is_reset: bool,
) -> Option<Vec<u8>> {
    None
}

/// Removes the state that an earlier visit left.
#[cfg(any(feature = "ssr", feature = "hydrate"))]
pub fn clear_persisted_snapshot(app_slug: &str, schema_version: u32) {
    if let Some(mut store) = WebSnapshotStore::browser(app_slug, schema_version) {
        store.clear();
    }
}

/// No-op when neither `feature = "ssr"` nor `feature = "hydrate"` is enabled.
#[cfg(not(any(feature = "ssr", feature = "hydrate")))]
pub fn clear_persisted_snapshot(_app_slug: &str, _schema_version: u32) {}

/// Node numbers and offsets of everything in `container` that is scrolled.
#[cfg(any(feature = "ssr", feature = "hydrate"))]
pub fn collect_scroll_offsets(container: &web_sys::Element) -> Vec<(u32, u32)> {
    let mut offsets = Vec::new();
    let Ok(list) = container.query_selector_all(".nv-s") else {
        return offsets;
    };
    let len = list.length();
    for i in 0..len {
        if let Some(node) = list.item(i)
            && let Ok(el) = node.dyn_into::<web_sys::Element>()
        {
            let top = el.scroll_top();
            if top > 0 {
                offsets.push((i, top as u32));
            }
        }
    }
    offsets
}

/// Captures a 0ms snapshot payload directly from the live mounted DOM + fresh `StyleSheetCache`
/// without requiring Rust SSR (`feature = "ssr"`).
#[cfg(all(not(feature = "ssr"), feature = "hydrate"))]
fn capture_live_dom_snapshot(
    session: &WebAppSession,
    container: &web_sys::Element,
    scroll_offsets: Vec<(u32, u32)>,
) -> Option<nativeview_backend_web::WebSnapshotPayload> {
    use nativeview_abi::NodeId;
    use nativeview_backend_web::{StyleSheetCache, WebSnapshotPayload, NV_BASE_RESET_CSS};

    let store = session.store();
    let backend = session.backend();
    let root_hash = backend.compute_ssr_tree_hash(store);

    if let Some(root_el) = backend.live_elements().get(&NodeId::ROOT) {
        let hash_hex = format!("{root_hash:016x}");
        let _ = root_el.set_attribute("data-nv-ssr-hash", &hash_hex);
    }

    let html = container.inner_html();
    if html.is_empty() {
        return None;
    }

    let mut sheet = StyleSheetCache::new();
    sheet.set_id_scope(backend.id_scope().map(str::to_owned));
    sheet.set_class_naming(backend.css_class_naming());
    sheet.sync_token_palettes(store);
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if !store.is_live(id) {
            continue;
        }
        let _ = sheet.resolve_node(store, id, backend.table_registry());
        for &cid in store.children(id).iter().rev() {
            stack.push(cid);
        }
    }
    let (style_css, rule_hashes) = sheet.serialize_css();

    Some(WebSnapshotPayload {
        schema_version: session.schema_version(),
        root_hash,
        base_css: NV_BASE_RESET_CSS.to_owned(),
        style_css,
        rule_hashes,
        html,
        scroll_offsets,
    })
}

#[cfg(any(feature = "ssr", feature = "hydrate"))]
fn persist_session_snapshot_inner(
    session: &mut WebAppSession,
    container: &web_sys::Element,
    snapshot_key: &str,
    last_hash: &Cell<u64>,
    force: bool,
) -> bool {
    let schema_version = session.schema_version();
    let scroll_offsets = collect_scroll_offsets(container);
    let Some((state_bytes, fp)) = session.snapshot_fingerprint(&scroll_offsets) else {
        return false;
    };
    if !force && last_hash.get() == fp {
        return false;
    }
    #[cfg(feature = "ssr")]
    let payload = session.render_canonical_snapshot_for_state(&state_bytes, scroll_offsets);
    #[cfg(all(not(feature = "ssr"), feature = "hydrate"))]
    let payload = capture_live_dom_snapshot(session, container, scroll_offsets);
    let Some(payload) = payload else {
        return false;
    };
    let Some(mut store) = WebSnapshotStore::browser(snapshot_key, schema_version) else {
        return false;
    };
    match store.save_all(&payload, &state_bytes) {
        Ok(_) => {
            last_hash.set(fp);
            true
        }
        Err(_) => false,
    }
}

/// Shared handle used by event callbacks and surface controllers to schedule or flush snapshots.
#[cfg(any(feature = "ssr", feature = "hydrate"))]
#[derive(Clone)]
pub struct SnapshotTrigger {
    session: Weak<RefCell<WebAppSession>>,
    container: web_sys::Element,
    snapshot_key: String,
    schema_version: u32,
    dirty: Rc<Cell<bool>>,
    last_hash: Rc<Cell<u64>>,
    timer_id: Rc<Cell<Option<i32>>>,
    timer_cb: DebounceCallbackSlot,
}

#[cfg(any(feature = "ssr", feature = "hydrate"))]
impl SnapshotTrigger {
    /// Marks state dirty and schedules a debounced snapshot save (`200ms` after the latest commit).
    pub fn schedule_debounced(&self) {
        self.dirty.set(true);
        let Some(window) = web_sys::window() else {
            return;
        };
        if let Some(id) = self.timer_id.take() {
            window.clear_timeout_with_handle(id);
        }
        let session = Weak::clone(&self.session);
        let container = self.container.clone();
        let snapshot_key = self.snapshot_key.clone();
        let last_hash = Rc::clone(&self.last_hash);
        let timer_id = Rc::clone(&self.timer_id);
        let cb = Closure::<dyn FnMut()>::new(move || {
            timer_id.set(None);
            if let Some(session) = session.upgrade()
                && let Ok(mut guard) = session.try_borrow_mut()
            {
                let _ = persist_session_snapshot_inner(
                    &mut guard,
                    &container,
                    &snapshot_key,
                    &last_hash,
                    false,
                );
            }
        });
        if let Ok(id) = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            SNAPSHOT_DEBOUNCE_MS,
        ) {
            self.timer_id.set(Some(id));
            *self.timer_cb.borrow_mut() = Some(cb);
        }
    }

    /// Immediately persists the latest canonical snapshot + binary state if dirty (or `force`).
    pub fn flush_now(&self, force: bool) -> bool {
        if let Some(id) = self.timer_id.take()
            && let Some(window) = web_sys::window()
        {
            window.clear_timeout_with_handle(id);
        }
        *self.timer_cb.borrow_mut() = None;
        if !force && !self.dirty.get() {
            return false;
        }
        let Some(session) = self.session.upgrade() else {
            return false;
        };
        let Ok(mut guard) = session.try_borrow_mut() else {
            return false;
        };
        let saved = persist_session_snapshot_inner(
            &mut guard,
            &self.container,
            &self.snapshot_key,
            &self.last_hash,
            force,
        );
        if saved {
            self.dirty.set(true);
        }
        saved
    }

    /// Cancels any pending write and clears all stored snapshot/state entries for this app.
    pub fn clear(&self) {
        if let Some(id) = self.timer_id.take()
            && let Some(window) = web_sys::window()
        {
            window.clear_timeout_with_handle(id);
        }
        *self.timer_cb.borrow_mut() = None;
        self.dirty.set(false);
        self.last_hash.set(0);
        clear_persisted_snapshot(&self.snapshot_key, self.schema_version);
    }
}

/// Owns `visibilitychange` + `pagehide` browser listeners and cleans them up on drop/unmount.
#[cfg(any(feature = "ssr", feature = "hydrate"))]
pub(crate) struct SnapshotPersistenceGuard {
    trigger: SnapshotTrigger,
    on_visibility: Option<Closure<dyn FnMut(web_sys::Event)>>,
    on_pagehide: Option<Closure<dyn FnMut(web_sys::Event)>>,
}

#[cfg(any(feature = "ssr", feature = "hydrate"))]
impl SnapshotPersistenceGuard {
    pub(crate) fn install(
        window: &web_sys::Window,
        session: &Rc<RefCell<WebAppSession>>,
        container: web_sys::Element,
        snapshot_key: String,
        initial_dirty: bool,
    ) -> Option<(Self, SnapshotTrigger)> {
        let schema_version = session.borrow().schema_version();
        let trigger = SnapshotTrigger {
            session: Rc::downgrade(session),
            container,
            snapshot_key,
            schema_version,
            dirty: Rc::new(Cell::new(initial_dirty)),
            last_hash: Rc::new(Cell::new(0)),
            timer_id: Rc::new(Cell::new(None)),
            timer_cb: Rc::new(RefCell::new(None)),
        };

        let trig_vis = trigger.clone();
        let on_visibility = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
            if let Some(doc) = web_sys::window().and_then(|w| w.document())
                && doc.visibility_state() == web_sys::VisibilityState::Hidden
            {
                let _ = trig_vis.flush_now(false);
            }
        });
        let registered_vis = window
            .document()
            .and_then(|doc| {
                doc.add_event_listener_with_callback(
                    "visibilitychange",
                    on_visibility.as_ref().unchecked_ref(),
                )
                .ok()
            })
            .is_some()
            .then_some(on_visibility);

        let trig_hide = trigger.clone();
        let on_pagehide = Closure::<dyn FnMut(web_sys::Event)>::new(move |_ev: web_sys::Event| {
            let _ = trig_hide.flush_now(false);
        });
        let registered_hide = window
            .add_event_listener_with_callback("pagehide", on_pagehide.as_ref().unchecked_ref())
            .is_ok()
            .then_some(on_pagehide);

        let guard = Self {
            trigger: trigger.clone(),
            on_visibility: registered_vis,
            on_pagehide: registered_hide,
        };
        Some((guard, trigger))
    }
}

#[cfg(any(feature = "ssr", feature = "hydrate"))]
impl Drop for SnapshotPersistenceGuard {
    fn drop(&mut self) {
        if let Some(id) = self.trigger.timer_id.take()
            && let Some(window) = web_sys::window()
        {
            window.clear_timeout_with_handle(id);
        }
        *self.trigger.timer_cb.borrow_mut() = None;
        if let Some(window) = web_sys::window() {
            if let Some(on_vis) = self.on_visibility.take()
                && let Some(doc) = window.document()
            {
                let _ = doc.remove_event_listener_with_callback(
                    "visibilitychange",
                    on_vis.as_ref().unchecked_ref(),
                );
            }
            if let Some(on_hide) = self.on_pagehide.take() {
                let _ = window.remove_event_listener_with_callback(
                    "pagehide",
                    on_hide.as_ref().unchecked_ref(),
                );
            }
        }
    }
}

/// No-op snapshot trigger handle when neither `feature = "ssr"` nor `feature = "hydrate"` is enabled.
#[cfg(not(any(feature = "ssr", feature = "hydrate")))]
#[derive(Clone)]
pub struct SnapshotTrigger(());

#[cfg(not(any(feature = "ssr", feature = "hydrate")))]
impl SnapshotTrigger {
    #[allow(dead_code)]
    pub(crate) const fn new_noop() -> Self {
        Self(())
    }
    /// No-op when neither `feature = "ssr"` nor `feature = "hydrate"` is enabled.
    pub fn schedule_debounced(&self) {}
    /// Returns `false` when neither `feature = "ssr"` nor `feature = "hydrate"` is enabled.
    pub fn flush_now(&self, _force: bool) -> bool {
        false
    }
    /// No-op when neither `feature = "ssr"` nor `feature = "hydrate"` is enabled.
    pub fn clear(&self) {}
}

#[cfg(not(any(feature = "ssr", feature = "hydrate")))]
pub(crate) struct SnapshotPersistenceGuard;

#[cfg(not(any(feature = "ssr", feature = "hydrate")))]
impl SnapshotPersistenceGuard {
    pub(crate) fn install(
        _window: &web_sys::Window,
        _session: &Rc<RefCell<WebAppSession>>,
        _container: web_sys::Element,
        _snapshot_key: String,
        _initial_dirty: bool,
    ) -> Option<(Self, SnapshotTrigger)> {
        None
    }
}
