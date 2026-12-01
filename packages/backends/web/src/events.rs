//! Direct typed keyboard/pointer/input event routing, CJK IME composition guards, and
//! refcounted lazy single-root `wasm32` DOM event delegation backed by [`SurfaceEventTracker`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nve_abi::hash::HashMap;
use nve_abi::{EventBatchBuf, EventFlags, EventId, InteractionEvent, NodeId, SurfaceId, TimestampUs};
use nve_tables::tables::{
    DragDrop, Interaction, Layout, Link, PointerCaptureMode, Scroll, ShortcutBindings, Shortcuts,
    TextInput,
};
use nve_tables::{PackedShortcutRule, PlatformKeyStyle, ShortcutInput};
use nve_store::{ChangeSet, HasEvents, NodeStore, NveTable, SurfaceEventTracker, TableSlot, TableStorage};

use nve_engine::drag::DragNodeMeta;
pub use crate::input_attrs::{ImeCompositionGuard, InputSyncTracker, IME_PROCESS_KEY_CODE};
use crate::RenderCallback;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::closure::Closure;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

#[cfg(target_arch = "wasm32")]
pub(crate) use crate::events_dom::RootEventDelegator;

/// Shared event-queue handles a live DOM listener (or a synthetic key down) pushes into.
#[derive(Clone)]
pub(crate) struct EventSinks {
    pub(crate) surface_id: Rc<Cell<SurfaceId>>,
    pub(crate) events: Rc<RefCell<EventBatchBuf>>,
    pub(crate) state: Rc<RefCell<WebEventState>>,
    pub(crate) on_event: Rc<RefCell<Option<RenderCallback>>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) native_sweeps: Rc<RefCell<crate::native_events::NativeEventSweeps>>,
}

impl EventSinks {
    /// Queues one key down for the app and notifies the host, which dispatches it synchronously
    /// and reports back ([`crate::WebBackend::report_key_unconsumed`]): `Some(true)` when the app
    /// left it unconsumed, `None` when the host reported nothing.
    pub(crate) fn dispatch_key_down(&self, ts: TimestampUs, target: NodeId, key: &str, code: &str, flags: EventFlags, key_code: u32) -> Option<bool> {
        self.state.borrow_mut().app_key_unconsumed = None;
        self.events.borrow_mut().push_key_down(self.surface_id.get(), target, ts, key, code, flags, key_code);
        notify_event(&self.on_event);
        self.state.borrow_mut().app_key_unconsumed.take()
    }
}

/// Dense node-kind flag: node carries a [`TextInput`] table.
pub const NODE_KIND_INPUT: u8 = 1 << 0;
/// Dense node-kind flag: node carries a [`Link`] table.
pub const NODE_KIND_LINK: u8 = 1 << 1;
/// Dense node-kind flag: node carries `PointerCaptureMode::OnPrimaryDown`.
pub const NODE_KIND_CAPTURE_PRIMARY: u8 = 1 << 2;
/// Dense node-kind flag: node carries `Interaction::disabled() == true`.
pub const NODE_KIND_DISABLED: u8 = 1 << 3;

/// Per-surface event subscription tracker + dense node-index kind flags.
#[derive(Debug, Clone)]
pub struct WebEventState {
    pub tracker: SurfaceEventTracker,
    pub node_kinds: Vec<u8>,
    pub drag_meta: Vec<DragNodeMeta>,
    pub drag_payloads: HashMap<NodeId, (String, String)>,
    pub input_count: u32,
    pub capture_count: u32,
    pub draggable_count: u32,
    pub drop_target_count: u32,
    /// Cached active declarative shortcut rules synced from `Shortcuts` rows for synchronous Web `preventDefault()`.
    pub active_shortcuts: Vec<PackedShortcutRule>,
    pub platform_key_style: PlatformKeyStyle,
    /// Whether the app left the keydown being delivered unconsumed, reported by the host right
    /// after its synchronous dispatch ([`crate::WebBackend::report_key_unconsumed`]) and read
    /// back inside the same DOM `keydown` callback (`None`: not dispatched).
    pub app_key_unconsumed: Option<bool>,
}

impl Default for WebEventState {
    fn default() -> Self {
        Self::new()
    }
}

impl WebEventState {
    pub fn new() -> Self {
        let mut tracker = SurfaceEventTracker::new();
        tracker.track::<Interaction>();
        tracker.track::<TextInput>();
        tracker.track::<Scroll>();
        tracker.track::<Layout>();
        tracker.track::<DragDrop>();
        Self {
            tracker,
            node_kinds: Vec::new(),
            drag_meta: Vec::new(),
            drag_payloads: HashMap::default(),
            input_count: 0,
            capture_count: 0,
            draggable_count: 0,
            drop_target_count: 0,
            active_shortcuts: Vec::new(),
            platform_key_style: detect_platform_key_style(),
            app_key_unconsumed: None,
        }
    }

    /// Returns `true` if the highest-priority active shortcut rule matching `input` requests
    /// `preventDefault()` (matching `ShortcutRegistry::resolve` priority shadowing).
    #[inline]
    pub fn matches_prevent_default_shortcut(
        &self,
        input: &ShortcutInput<'_>,
        platform: PlatformKeyStyle,
    ) -> bool {
        if self.active_shortcuts.is_empty() || input.is_ime_composition() {
            return false;
        }
        self.active_shortcuts
            .iter()
            .find(|rule| rule.matches_non_ime(input, platform))
            .is_some_and(|rule| rule.prevent_default())
    }

    #[inline]
    pub fn is_input(&self, id: NodeId) -> bool {
        (self.node_kinds.get(id.index()).copied().unwrap_or(0) & NODE_KIND_INPUT) != 0
    }

    #[inline]
    pub fn is_link(&self, id: NodeId) -> bool {
        (self.node_kinds.get(id.index()).copied().unwrap_or(0) & NODE_KIND_LINK) != 0
    }

    #[inline]
    pub fn has_capture_primary(&self, id: NodeId) -> bool {
        (self.node_kinds.get(id.index()).copied().unwrap_or(0) & NODE_KIND_CAPTURE_PRIMARY) != 0
    }

    #[inline]
    pub fn is_disabled(&self, id: NodeId) -> bool {
        (self.node_kinds.get(id.index()).copied().unwrap_or(0) & NODE_KIND_DISABLED) != 0
    }

    #[inline]
    pub fn drag_meta(&self, id: NodeId) -> DragNodeMeta {
        self.drag_meta
            .get(id.index())
            .copied()
            .unwrap_or(DragNodeMeta::EMPTY)
    }

    #[inline]
    pub fn is_draggable(&self, id: NodeId) -> bool {
        self.drag_meta(id).is_draggable()
    }

    #[inline]
    pub fn drag_payload(&self, id: NodeId) -> (&str, &str) {
        self.drag_payloads
            .get(&id)
            .map_or(("", ""), |(m, d)| (m.as_str(), d.as_str()))
    }

    #[inline]
    pub fn listens<T: HasEvents>(&self, id: NodeId, event: T::Event) -> bool {
        self.tracker.listeners_of::<T>(id).contains(event)
    }

    pub fn sync(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        on_transition: impl FnMut(TableSlot, EventId, bool),
    ) {
        for &removed in &changes.removed {
            let idx = removed.index();
            if idx < self.node_kinds.len() {
                let prev = self.node_kinds[idx];
                if (prev & NODE_KIND_INPUT) != 0 {
                    self.input_count = self.input_count.saturating_sub(1);
                }
                if (prev & NODE_KIND_CAPTURE_PRIMARY) != 0 {
                    self.capture_count = self.capture_count.saturating_sub(1);
                }
                self.node_kinds[idx] = 0;
            }
            if idx < self.drag_meta.len() {
                let prev = self.drag_meta[idx];
                if prev.is_draggable() {
                    self.draggable_count = self.draggable_count.saturating_sub(1);
                }
                if prev.is_drop_target() {
                    self.drop_target_count = self.drop_target_count.saturating_sub(1);
                }
                self.drag_meta[idx] = DragNodeMeta::EMPTY;
            }
            self.drag_payloads.remove(&removed);
        }
        for &id in changes.created.iter().chain(changes.touched.iter()) {
            if !store.is_live(id) {
                continue;
            }
            let mut next = 0u8;
            if store.has::<TextInput>(id) {
                next |= NODE_KIND_INPUT;
            }
            if store.has::<Link>(id) {
                next |= NODE_KIND_LINK;
            }
            if let Some(inter) = store.try_row::<Interaction>(id) {
                if inter.disabled() {
                    next |= NODE_KIND_DISABLED;
                } else if inter.capture_mode() == PointerCaptureMode::OnPrimaryDown {
                    next |= NODE_KIND_CAPTURE_PRIMARY;
                }
            }
            let idx = id.index();
            let prev = self.node_kinds.get(idx).copied().unwrap_or(0);
            if prev != next {
                if (next != 0) && idx >= self.node_kinds.len() {
                    self.node_kinds.resize(idx + 1, 0);
                }
                if idx < self.node_kinds.len() {
                    self.node_kinds[idx] = next;
                }
                match ((prev & NODE_KIND_INPUT) != 0, (next & NODE_KIND_INPUT) != 0) {
                    (false, true) => self.input_count += 1,
                    (true, false) => self.input_count = self.input_count.saturating_sub(1),
                    _ => {}
                }
                match (
                    (prev & NODE_KIND_CAPTURE_PRIMARY) != 0,
                    (next & NODE_KIND_CAPTURE_PRIMARY) != 0,
                ) {
                    (false, true) => self.capture_count += 1,
                    (true, false) => self.capture_count = self.capture_count.saturating_sub(1),
                    _ => {}
                }
            }
            let next_drag = if let Some(dd) = store.try_row::<DragDrop>(id) {
                let mime = dd.drag_mime();
                let data = dd.drag_data();
                if mime.is_empty() && data.is_empty() {
                    self.drag_payloads.remove(&id);
                } else {
                    match self.drag_payloads.get_mut(&id) {
                        Some((m, d)) => {
                            if m != mime {
                                m.clear();
                                m.push_str(mime);
                            }
                            if d != data {
                                d.clear();
                                d.push_str(data);
                            }
                        }
                        None => {
                            self.drag_payloads
                                .insert(id, (mime.to_owned(), data.to_owned()));
                        }
                    }
                }
                DragNodeMeta::from_parts(dd.draggable(), dd.accept(), dd.drop_effect())
            } else {
                self.drag_payloads.remove(&id);
                DragNodeMeta::EMPTY
            };
            let prev_drag = self.drag_meta.get(idx).copied().unwrap_or(DragNodeMeta::EMPTY);
            if prev_drag != next_drag {
                if !next_drag.is_empty() && idx >= self.drag_meta.len() {
                    self.drag_meta.resize(idx + 1, DragNodeMeta::EMPTY);
                }
                if idx < self.drag_meta.len() {
                    self.drag_meta[idx] = next_drag;
                }
                match (prev_drag.is_draggable(), next_drag.is_draggable()) {
                    (false, true) => self.draggable_count += 1,
                    (true, false) => self.draggable_count = self.draggable_count.saturating_sub(1),
                    _ => {}
                }
                match (prev_drag.is_drop_target(), next_drag.is_drop_target()) {
                    (false, true) => self.drop_target_count += 1,
                    (true, false) => {
                        self.drop_target_count = self.drop_target_count.saturating_sub(1);
                    }
                    _ => {}
                }
            }
        }
        self.sync_active_shortcuts(store, changes);
        self.tracker.sync(store, changes, on_transition);
    }

    fn sync_active_shortcuts(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let should_refresh = changes.table(Shortcuts::slot()).is_some()
            || !changes.removed.is_empty()
            || !changes.resources_defined.is_empty()
            || !changes.resources_released.is_empty();
        if !should_refresh {
            return;
        }
        self.active_shortcuts.clear();
        let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Shortcuts::slot())
        else {
            return;
        };
        for &nid in owners.iter().take(row_count) {
            if nid.is_null() || !store.is_live(nid) {
                continue;
            }
            if let Some(row) = store.try_row::<Shortcuts>(nid)
                && let Some(view) = store.resource::<ShortcutBindings>(row.bindings())
            {
                self.active_shortcuts.extend(view.iter());
            }
        }
    }

    /// Whether any live node is draggable or has an active `DragStart`/`DragEnd` listener.
    #[inline]
    pub fn want_drag_source_listeners(&self) -> bool {
        self.draggable_count > 0
            || self
                .tracker
                .has_active_of::<nve_tables::tables::DragDrop>(nve_abi::DragDropEvent::DragStart)
            || self
                .tracker
                .has_active_of::<nve_tables::tables::DragDrop>(nve_abi::DragDropEvent::DragEnd)
    }

    /// Whether any live node has an active `DragMove` listener.
    #[inline]
    pub fn want_drag_move_listener(&self) -> bool {
        self.tracker
            .has_active_of::<nve_tables::tables::DragDrop>(nve_abi::DragDropEvent::DragMove)
    }

    /// Whether any live node is a drop target (`[INV:drag-drop-zero-idle-listeners]`).
    #[inline]
    pub fn want_drop_target_listeners(&self) -> bool {
        self.drop_target_count > 0
    }

    pub fn reset(&mut self) {
        self.tracker.reset();
        self.node_kinds.fill(0);
        self.drag_meta.fill(DragNodeMeta::EMPTY);
        self.drag_payloads.clear();
        self.input_count = 0;
        self.capture_count = 0;
        self.draggable_count = 0;
        self.drop_target_count = 0;
        self.active_shortcuts.clear();
    }
}

fn detect_platform_key_style() -> PlatformKeyStyle {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(nav) = web_sys::window().map(|w| w.navigator()) {
            let platform = nav.platform().unwrap_or_default();
            let ua = nav.user_agent().unwrap_or_default();
            return PlatformKeyStyle::from_browser_strings(&platform, &ua);
        }
    }
    PlatformKeyStyle::current_compile_target()
}

/// Returns `true` if `id` or any ancestor up to the root has `Interaction::disabled() == true`.
pub fn is_ancestor_disabled(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..nve_layout::MAX_TREE_DEPTH {
        let Some(nid) = cur else {
            break;
        };
        if store
            .try_row::<Interaction>(nid)
            .is_some_and(|i| i.disabled())
        {
            return true;
        }
        cur = store.parent(nid).filter(|&p| p != nid);
    }
    false
}

/// Finds the first eligible `OnPrimaryDown` capture target in an innermost-first ancestor chain
/// `[(node_id, dom_disabled, has_dom_capture_attr)]`, returning `None` if ANY node in the full
/// ancestor chain is disabled.
pub fn find_capture_target_in_chain(
    st: &WebEventState,
    chain: &[(NodeId, bool, bool)],
) -> Option<usize> {
    if chain
        .iter()
        .any(|&(id, dom_disabled, _)| dom_disabled || st.is_disabled(id))
    {
        return None;
    }
    chain
        .iter()
        .position(|&(id, _, has_dom_capture)| st.has_capture_primary(id) || has_dom_capture)
}

/// Resolves `(target_id, extra_flags)` for a `PointerDown` event:
/// - During active pointer capture, chorded non-primary `pointerdown` routes directly to `cap_id`
///   with `CAPTURE | NO_BUBBLE`, gated strictly on `cap_id`'s direct `PointerDown` listener.
/// - Otherwise gates on any ancestor listener in `chain_ids` and flags `CAPTURE` when primary
///   capture was just acquired.
pub fn resolve_pointerdown_dispatch(
    st: &WebEventState,
    chain_ids: &[NodeId],
    active_cap: Option<NodeId>,
    newly_captured: bool,
    button: i16,
) -> Option<(NodeId, EventFlags)> {
    if button != 0
        && let Some(cap_id) = active_cap
    {
        return st
            .listens::<Interaction>(cap_id, InteractionEvent::PointerDown)
            .then_some((cap_id, EventFlags::CAPTURE | EventFlags::NO_BUBBLE));
    }
    let &target_id = chain_ids.first()?;
    let listens = chain_ids
        .iter()
        .any(|&id| st.listens::<Interaction>(id, InteractionEvent::PointerDown));
    if !listens {
        return None;
    }
    let extra = if newly_captured {
        EventFlags::CAPTURE
    } else {
        EventFlags::EMPTY
    };
    Some((target_id, extra))
}

/// Returns `true` when an `<a href="...">` explicitly opts out of client-side SPA interception
/// via `data-nve-hard-nav="true"`.
#[inline]
pub fn is_hard_nav_anchor(hard_nav_attr: Option<&str>) -> bool {
    hard_nav_attr.is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
}

/// Returns `true` when `href` is a same-page fragment anchor (`#section`, not bare `#` or a path
/// with a fragment such as `/docs#section`).
#[inline]
pub fn is_same_page_hash_href(href: Option<&str>) -> bool {
    href.is_some_and(|v| v.trim().strip_prefix('#').is_some_and(|frag| !frag.is_empty()))
}

/// Returns `true` when `href` resolves to a same-origin HTTP(S) destination (relative path/query/
/// hash, or an absolute/protocol-relative URL matching `page_origin`). Returns `false` for
/// cross-origin URLs and non-HTTP(S) schemes (`mailto:`, `tel:`, `javascript:`, etc.) so SPA
/// `Press` click handlers never silently swallow external or protocol navigation.
pub fn is_same_origin_http_href(href: Option<&str>, page_origin: Option<&str>) -> bool {
    let raw = match href.map(str::trim) {
        Some(v) if !v.is_empty() => v,
        _ => return false,
    };
    if let Some(rest) = raw.strip_prefix("//") {
        let Some(origin) = page_origin.map(str::trim).filter(|o| !o.is_empty()) else {
            return false;
        };
        let Some(origin_auth) = origin
            .strip_prefix("https://")
            .or_else(|| origin.strip_prefix("http://"))
            .or_else(|| origin.split_once("://").map(|(_, a)| a))
            .map(|a| a.trim_end_matches('/'))
        else {
            return false;
        };
        let href_auth = rest.split(['/', '?', '#']).next().unwrap_or("");
        return !href_auth.is_empty() && href_auth.eq_ignore_ascii_case(origin_auth);
    }
    if raw.starts_with('/') || raw.starts_with('#') || raw.starts_with('?') {
        return true;
    }
    // Detect RFC 3986 URI scheme before any `/`, `?`, or `#`.
    let head = raw.split(['/', '?', '#']).next().unwrap_or("");
    if let Some((scheme, after_colon)) = head.split_once(':')
        && !scheme.is_empty()
        && scheme.as_bytes()[0].is_ascii_alphabetic()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return false;
        }
        let Some(origin) = page_origin.map(str::trim).filter(|o| !o.is_empty()) else {
            return false;
        };
        let Some(rest) = raw[scheme.len() + 1..].strip_prefix("//") else {
            let _ = after_colon;
            return false;
        };
        let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
        if auth.is_empty() {
            return false;
        }
        let href_origin = format!("{scheme}://{auth}");
        return href_origin.eq_ignore_ascii_case(origin.trim_end_matches('/'));
    }
    true
}

/// Returns `true` when a hydrated click on an `<a href="...">` inside an interactive
/// `InteractionEvent::Press` node should call `preventDefault()` and emit `Press` for
/// zero-reload SPA navigation.
#[inline]
pub fn should_intercept_anchor_click(
    button: i16,
    meta: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
    target_attr: Option<&str>,
    has_download: bool,
) -> bool {
    if button != 0 || meta || ctrl || shift || alt || has_download {
        return false;
    }
    if let Some(target) = target_attr {
        let trimmed = target.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("_self") {
            return false;
        }
    }
    true
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn now_us() -> TimestampUs {
    let us = web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| (p.now() * 1000.0) as u64)
        .unwrap_or(0);
    TimestampUs(us)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn read_dom_input_value(el: &web_sys::Element) -> String {
    crate::input_attrs::read_dom_control_value(el).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn target_to_element(target: Option<web_sys::EventTarget>) -> Option<web_sys::Element> {
    let t = target?;
    if let Ok(el) = t.clone().dyn_into::<web_sys::Element>() {
        Some(el)
    } else if let Ok(node) = t.dyn_into::<web_sys::Node>() {
        node.parent_element()
    } else {
        None
    }
}

#[cfg(target_arch = "wasm32")]
pub use crate::document_host::{find_owned_by_id, owned_target};

/// `data-nve-id` chain from `start` up to the surface mount `root`, innermost first. Empty when
/// `start` lies inside a nested surface (the walk meets another mount root first) or outside
/// `root`: every root listener resolves targets through here, so a surface never attributes a
/// nested island's events to its own nodes ([INV:web-surface-event-ownership]).
#[cfg(target_arch = "wasm32")]
pub(crate) fn collect_ancestors(
    start: &web_sys::Element,
    root: &web_sys::Element,
) -> Vec<(NodeId, web_sys::Element)> {
    let mut out = Vec::with_capacity(8);
    let mut cur = Some(start.clone());
    while let Some(el) = cur {
        let is_root = el.is_same_node(Some(root));
        if !is_root && el.has_attribute(crate::document_host::MOUNT_ROOT_ATTR) {
            out.clear();
            return out;
        }
        if let Some(id) = el
            .get_attribute("data-nve-id")
            .and_then(|raw| crate::key_events::parse_dom_node_id(&raw))
        {
            out.push((id, el.clone()));
        }
        if is_root {
            return out;
        }
        cur = el.parent_element();
    }
    out.clear();
    out
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct DomListenerGuard {
    target: web_sys::EventTarget,
    name: &'static str,
    capture: bool,
    cb: Closure<dyn Fn(web_sys::Event)>,
}

#[cfg(target_arch = "wasm32")]
impl DomListenerGuard {
    pub(crate) fn attach(
        target: web_sys::EventTarget,
        name: &'static str,
        capture: bool,
        cb: Closure<dyn Fn(web_sys::Event)>,
    ) -> Self {
        let _ = target.add_event_listener_with_callback_and_bool(
            name,
            cb.as_ref().unchecked_ref(),
            capture,
        );
        Self {
            target,
            name,
            capture,
            cb,
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for DomListenerGuard {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback_and_bool(
            self.name,
            self.cb.as_ref().unchecked_ref(),
            self.capture,
        );
    }
}

pub(crate) fn notify_event(on_event: &Rc<RefCell<Option<RenderCallback>>>) {
    let cb = on_event.borrow().clone();
    if let Some(cb) = cb {
        cb();
    }
}
