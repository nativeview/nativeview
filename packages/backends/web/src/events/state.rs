//! Direct typed keyboard/pointer/input event routing, CJK IME composition guards, and
//! refcounted lazy single-root `wasm32` DOM event delegation backed by [`SurfaceEventTracker`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_abi::{DragPayload, EventBatchBuf, EventFlags, EventId, InteractionEvent, NodeId, SurfaceId, TimestampUs};
use nativeview_tables::tables::{Accessibility, DragDrop, Interaction, KeyboardDismissMode, Layout, PointerCaptureMode, Scroll};
use nativeview_store::{ChangeSet, HasEvents, NodeStore, SurfaceEventTracker, TableSlot};

use nativeview_engine::drag::{build_internal_drag_payload, DragNodeMeta, DragPayloadRegistry};
use crate::RenderCallback;

#[cfg(target_arch = "wasm32")]
pub(crate) use crate::events_dom::RootEventDelegator;
#[cfg(target_arch = "wasm32")]
pub use super::wasm_helpers::{
    collect_ancestors, collect_ancestors_into, find_owned_by_id, for_each_owned_ancestor,
    node_element_target, now_us, owned_child_index, owned_target, project_active, root_active_element,
    target_to_element, DomListenerGuard,
};

/// Shared event-queue handles a live DOM listener (or a synthetic key down) pushes into.
#[derive(Clone)]
pub(crate) struct EventSinks {
    pub(crate) surface_id: Rc<Cell<SurfaceId>>,
    pub(crate) events: Rc<RefCell<EventBatchBuf>>,
    pub(crate) state: Rc<RefCell<WebEventState>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) interaction: Rc<RefCell<nativeview_engine::InteractionTracker>>,
    pub(crate) on_event: Rc<RefCell<Option<RenderCallback>>>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) native_sweeps: Rc<RefCell<crate::native_events::NativeEventSweeps>>,
}

impl EventSinks {
    /// Queues one key down for the app and notifies the host, which dispatches it synchronously
    /// and reports back ([`crate::WebBackend::report_key_outcome`]): the app's
    /// [`nativeview_abi::KeyOutcome`], `None` when the host reported nothing.
    pub(crate) fn dispatch_key_down(&self, ts: TimestampUs, target: NodeId, key: &str, code: &str, flags: EventFlags, key_code: u32) -> Option<nativeview_abi::KeyOutcome> {
        self.state.borrow_mut().app_key_outcome = None;
        self.events.borrow_mut().push_key_down(nativeview_abi::KeyEventInput { surface: self.surface_id.get(), node: target, timestamp: ts, key, code, flags, key_code });
        notify_event(&self.on_event);
        self.state.borrow_mut().app_key_outcome.take()
    }

    /// Wakes the host event pump when live DOM interaction state changed on a surface with active
    /// `LayoutEvent::Visibility` subscribers so style-driven visibility transitions re-evaluate even
    /// when no app `Interaction` event was queued.
    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn notify_interaction_refresh(&self) {
        if self.state.borrow().want_visibility_observer() {
            notify_event(&self.on_event);
        }
    }
}

/// Dense node-kind flag: node carries a registered [`crate::WebTableCaps::VALUE_CONTROL`] table.
pub const NODE_KIND_VALUE_CONTROL: u8 = 1 << 0;
/// Dense node-kind flag: node carries `PointerCaptureMode::OnPrimaryDown`.
pub const NODE_KIND_CAPTURE_PRIMARY: u8 = 1 << 2;
/// Dense node-kind flag: node carries `Interaction::disabled() == true`.
pub const NODE_KIND_DISABLED: u8 = 1 << 3;
/// Dense node-kind flag: node carries `Interaction::global_key_target() == true`.
pub const NODE_KIND_GLOBAL_KEY_TARGET: u8 = 1 << 4;
/// Dense node-kind flag: node carries `Interaction::keep_focus_on_press() == true`.
pub const NODE_KIND_KEEP_FOCUS: u8 = 1 << 5;
/// Dense node-kind flag: scroll container has `Scroll::keyboard_dismiss_mode != None`.
pub const NODE_KIND_KEYBOARD_DISMISS_ON_DRAG: u8 = 1 << 6;
/// Dense node-kind flag: node carries `Accessibility::until_found() == true`.
pub const NODE_KIND_UNTIL_FOUND: u8 = 1 << 7;

/// Per-surface event subscription tracker + dense node-index kind flags.
#[derive(Debug, Clone)]
pub struct WebEventState {
    /// Core event listener subscription tracker across tracked table slots.
    pub tracker: SurfaceEventTracker,
    /// Dense per-node-index `NODE_KIND_*` bitflags.
    pub node_kinds: Vec<u8>,
    /// Dense per-node-index drag-and-drop metadata flags.
    pub drag_meta: Vec<DragNodeMeta>,
    /// Explicit `(mime, data)` drag payloads indexed by [`NodeId`].
    pub drag_payloads: HashMap<NodeId, (String, String)>,
    /// Contributor-supplied [`DragPayload`]s indexed by [`NodeId`].
    pub contributed_drag_payloads: HashMap<NodeId, DragPayload>,
    /// Number of live nodes carrying [`NODE_KIND_VALUE_CONTROL`].
    pub value_control_count: u32,
    /// Number of live nodes carrying [`NODE_KIND_CAPTURE_PRIMARY`].
    pub capture_count: u32,
    /// Number of live nodes carrying [`NODE_KIND_GLOBAL_KEY_TARGET`].
    pub global_key_target_count: u32,
    /// Number of live nodes carrying [`NODE_KIND_KEEP_FOCUS`].
    pub keep_focus_count: u32,
    /// Number of live scroll containers carrying [`NODE_KIND_KEYBOARD_DISMISS_ON_DRAG`].
    pub keyboard_dismiss_scroll_count: u32,
    /// Number of live nodes carrying [`NODE_KIND_UNTIL_FOUND`].
    pub until_found_count: u32,
    /// Number of live draggable nodes.
    pub draggable_count: u32,
    /// Number of live drop-target nodes.
    pub drop_target_count: u32,
    /// The app's outcome for the keydown being delivered, reported by the host right
    /// after its synchronous dispatch ([`crate::WebBackend::report_key_outcome`]) and read
    /// back inside the same DOM `keydown` callback (`None`: not dispatched).
    pub app_key_outcome: Option<nativeview_abi::KeyOutcome>,
    /// Whether the app called `EventCx::prevent_default()` during synchronous dispatch.
    pub app_default_prevented: bool,
    /// Live nodes subscribing to `InteractionEvent::Wheel` (for per-element non-passive wheel).
    pub wheel_nodes: Vec<NodeId>,
}

impl Default for WebEventState {
    fn default() -> Self {
        Self::new()
    }
}

impl WebEventState {
    /// Creates an empty [`WebEventState`] tracking core `Interaction`, `Scroll`, `Layout`, and `DragDrop` events.
    pub fn new() -> Self {
        let mut tracker = SurfaceEventTracker::new();
        tracker.track::<Interaction>();
        tracker.track::<Scroll>();
        tracker.track::<Layout>();
        tracker.track::<DragDrop>();
        Self {
            tracker, node_kinds: Vec::new(), drag_meta: Vec::new(),
            drag_payloads: HashMap::default(), contributed_drag_payloads: HashMap::default(),
            value_control_count: 0, capture_count: 0, global_key_target_count: 0,
            keep_focus_count: 0, keyboard_dismiss_scroll_count: 0, until_found_count: 0,
            draggable_count: 0, drop_target_count: 0, app_key_outcome: None,
            app_default_prevented: false, wheel_nodes: Vec::new(),
        }
    }

    /// Returns `true` when `id` carries a registered value-control plugin table.
    #[inline]
    pub fn is_value_control(&self, id: NodeId) -> bool {
        (self.node_kinds.get(id.index()).copied().unwrap_or(0) & NODE_KIND_VALUE_CONTROL) != 0
    }

    /// Returns `true` when `id` subscribes to `event` on table `slot`.
    #[inline]
    pub fn listens_slot(&self, slot: TableSlot, id: NodeId, event: EventId) -> bool {
        (self.tracker.listeners(slot, id) & (1u32 << event.0)) != 0
    }

    /// Returns `true` when any live node subscribes to any event on table `slot`.
    #[inline]
    pub fn has_active_slot(&self, slot: TableSlot) -> bool {
        self.tracker.active_mask(slot) != 0
    }

    /// Returns `true` when any live node subscribes to `event` on table `slot`.
    #[inline]
    pub fn has_active_slot_event(&self, slot: TableSlot, event: EventId) -> bool {
        (self.tracker.active_mask(slot) & (1u32 << event.0)) != 0
    }

    /// Returns `true` when `id` requests primary-button pointer capture (`OnPrimaryDown`).
    #[inline] pub fn has_capture_primary(&self, id: NodeId) -> bool { (self.node_kinds.get(id.index()).copied().unwrap_or(0) & NODE_KIND_CAPTURE_PRIMARY) != 0 }
    /// Returns `true` when `id` has `Interaction::disabled() == true`.
    #[inline] pub fn is_disabled(&self, id: NodeId) -> bool { (self.node_kinds.get(id.index()).copied().unwrap_or(0) & NODE_KIND_DISABLED) != 0 }
    /// Returns `true` when `id` is a scroll container with `keyboard_dismiss_mode != None`.
    #[inline] pub fn has_keyboard_dismiss_on_drag(&self, id: NodeId) -> bool { (self.node_kinds.get(id.index()).copied().unwrap_or(0) & NODE_KIND_KEYBOARD_DISMISS_ON_DRAG) != 0 }

    /// Returns the cached [`DragNodeMeta`] for `id`.
    #[inline]
    pub fn drag_meta(&self, id: NodeId) -> DragNodeMeta {
        self.drag_meta
            .get(id.index())
            .copied()
            .unwrap_or(DragNodeMeta::EMPTY)
    }

    /// Returns `true` when `id` is marked draggable.
    #[inline]
    pub fn is_draggable(&self, id: NodeId) -> bool {
        self.drag_meta(id).is_draggable()
    }

    /// Returns the explicit `(mime, data)` drag payload strings cached for `id`.
    #[inline]
    pub fn drag_payload(&self, id: NodeId) -> (&str, &str) {
        self.drag_payloads.get(&id).map_or(("", ""), |(m, d)| (m.as_str(), d.as_str()))
    }

    /// Resolves the drag-start [`DragPayload`] for `id`: explicit non-empty `DragDrop::drag_data`
    /// takes precedence over any registered [`nativeview_engine::drag::DragPayloadContributor`].
    #[inline]
    pub fn resolve_drag_payload(&self, id: NodeId) -> DragPayload {
        let (mime, data) = self.drag_payload(id);
        if data.is_empty() && let Some(c) = self.contributed_drag_payloads.get(&id) { return c.clone(); }
        build_internal_drag_payload(mime, data)
    }

    /// Returns `true` when `id` subscribes to typed event `event` on table `T`.
    #[inline]
    pub fn listens<T: HasEvents>(&self, id: NodeId, event: T::Event) -> bool {
        self.tracker.listeners_of::<T>(id).contains(event)
    }

    /// Incrementally updates event subscriptions and node-kind flags from `changes`.
    pub fn sync(&mut self, store: &NodeStore, changes: &ChangeSet, on_transition: impl FnMut(TableSlot, EventId, bool)) {
        self.sync_with_controls(store, changes, 0, on_transition);
    }

    /// Variant of [`Self::sync`] tracking value-control tables indicated by `value_control_mask`.
    pub fn sync_with_controls(&mut self, store: &NodeStore, changes: &ChangeSet, value_control_mask: u128, on_transition: impl FnMut(TableSlot, EventId, bool)) {
        self.sync_with_controls_and_drag(store, changes, value_control_mask, None, on_transition);
    }

    /// Variant of [`Self::sync`] tracking both value controls and optional [`DragPayloadRegistry`] contributors.
    pub fn sync_with_controls_and_drag(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        value_control_mask: u128,
        drag_contributors: Option<&DragPayloadRegistry>,
        on_transition: impl FnMut(TableSlot, EventId, bool),
    ) {
        #[inline]
        fn adjust_count(count: &mut u32, prev: bool, next: bool) {
            match (prev, next) {
                (false, true) => *count += 1,
                (true, false) => *count = count.saturating_sub(1),
                _ => {}
            }
        }
        for &removed in &changes.removed {
            let idx = removed.index();
            if idx < self.node_kinds.len() {
                let prev = self.node_kinds[idx];
                adjust_count(&mut self.value_control_count, (prev & NODE_KIND_VALUE_CONTROL) != 0, false);
                adjust_count(&mut self.capture_count, (prev & NODE_KIND_CAPTURE_PRIMARY) != 0, false);
                adjust_count(&mut self.global_key_target_count, (prev & NODE_KIND_GLOBAL_KEY_TARGET) != 0, false);
                adjust_count(&mut self.keep_focus_count, (prev & NODE_KIND_KEEP_FOCUS) != 0, false);
                adjust_count(&mut self.keyboard_dismiss_scroll_count, (prev & NODE_KIND_KEYBOARD_DISMISS_ON_DRAG) != 0, false);
                adjust_count(&mut self.until_found_count, (prev & NODE_KIND_UNTIL_FOUND) != 0, false);
                self.node_kinds[idx] = 0;
            }
            if nativeview_tables::usage::drag_drop_used() {
                if idx < self.drag_meta.len() {
                    let prev = self.drag_meta[idx];
                    adjust_count(&mut self.draggable_count, prev.is_draggable(), false);
                    adjust_count(&mut self.drop_target_count, prev.is_drop_target(), false);
                    self.drag_meta[idx] = DragNodeMeta::EMPTY;
                }
                self.drag_payloads.remove(&removed);
                self.contributed_drag_payloads.remove(&removed);
            }
            if !self.wheel_nodes.is_empty() { self.wheel_nodes.retain(|&n| n != removed); }
        }
        let active_contribs = if nativeview_tables::usage::drag_drop_used() {
            drag_contributors.filter(|r| !r.is_empty())
        } else {
            None
        };
        for &id in changes.created.iter().chain(changes.touched.iter()) {
            if !store.is_live(id) {
                continue;
            }
            let mut next = 0u8;
            if value_control_mask != 0 && (store.node_tables(id).raw() & value_control_mask) != 0 {
                next |= NODE_KIND_VALUE_CONTROL;
            }
            if let Some(inter) = store.try_row::<Interaction>(id) {
                if inter.disabled() { next |= NODE_KIND_DISABLED; }
                else if inter.capture_mode() == PointerCaptureMode::OnPrimaryDown { next |= NODE_KIND_CAPTURE_PRIMARY; }
                if inter.global_key_target() { next |= NODE_KIND_GLOBAL_KEY_TARGET; }
                if inter.keep_focus_on_press() { next |= NODE_KIND_KEEP_FOCUS; }
                if inter.listeners().contains(nativeview_abi::InteractionEvent::Wheel) {
                    if !self.wheel_nodes.contains(&id) { self.wheel_nodes.push(id); }
                } else if !self.wheel_nodes.is_empty() {
                    self.wheel_nodes.retain(|&n| n != id);
                }
            } else if !self.wheel_nodes.is_empty() {
                self.wheel_nodes.retain(|&n| n != id);
            }
            if let Some(scroll) = store.try_row::<Scroll>(id)
                && scroll.keyboard_dismiss_mode() != KeyboardDismissMode::None
            {
                next |= NODE_KIND_KEYBOARD_DISMISS_ON_DRAG;
            }
            if store.try_row::<Accessibility>(id).is_some_and(|a| a.until_found()) {
                next |= NODE_KIND_UNTIL_FOUND;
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
                adjust_count(&mut self.value_control_count, (prev & NODE_KIND_VALUE_CONTROL) != 0, (next & NODE_KIND_VALUE_CONTROL) != 0);
                adjust_count(&mut self.capture_count, (prev & NODE_KIND_CAPTURE_PRIMARY) != 0, (next & NODE_KIND_CAPTURE_PRIMARY) != 0);
                adjust_count(&mut self.global_key_target_count, (prev & NODE_KIND_GLOBAL_KEY_TARGET) != 0, (next & NODE_KIND_GLOBAL_KEY_TARGET) != 0);
                adjust_count(&mut self.keep_focus_count, (prev & NODE_KIND_KEEP_FOCUS) != 0, (next & NODE_KIND_KEEP_FOCUS) != 0);
                adjust_count(&mut self.keyboard_dismiss_scroll_count, (prev & NODE_KIND_KEYBOARD_DISMISS_ON_DRAG) != 0, (next & NODE_KIND_KEYBOARD_DISMISS_ON_DRAG) != 0);
                adjust_count(&mut self.until_found_count, (prev & NODE_KIND_UNTIL_FOUND) != 0, (next & NODE_KIND_UNTIL_FOUND) != 0);
            }
            if nativeview_tables::usage::drag_drop_used() {
                let next_drag = if let Some(dd) = store.try_row::<DragDrop>(id) {
                    let (mime, data) = (dd.drag_mime(), dd.drag_data());
                    if mime.is_empty() && data.is_empty() {
                        self.drag_payloads.remove(&id);
                    } else if let Some((m, d)) = self.drag_payloads.get_mut(&id) {
                        if m != mime { m.clear(); m.push_str(mime); }
                        if d != data { d.clear(); d.push_str(data); }
                    } else {
                        self.drag_payloads.insert(id, (mime.to_owned(), data.to_owned()));
                    }
                    if data.is_empty() && let Some(p) = active_contribs.and_then(|r| r.contribute(store, id)) {
                        self.contributed_drag_payloads.insert(id, p);
                    } else {
                        self.contributed_drag_payloads.remove(&id);
                    }
                    DragNodeMeta::from_parts(dd.draggable(), dd.accept(), dd.drop_effect())
                } else {
                    self.drag_payloads.remove(&id);
                    self.contributed_drag_payloads.remove(&id);
                    DragNodeMeta::EMPTY
                };
                let prev_drag = self.drag_meta.get(idx).copied().unwrap_or(DragNodeMeta::EMPTY);
                if prev_drag != next_drag {
                    if !next_drag.is_empty() && idx >= self.drag_meta.len() { self.drag_meta.resize(idx + 1, DragNodeMeta::EMPTY); }
                    if idx < self.drag_meta.len() { self.drag_meta[idx] = next_drag; }
                    adjust_count(&mut self.draggable_count, prev_drag.is_draggable(), next_drag.is_draggable());
                    adjust_count(&mut self.drop_target_count, prev_drag.is_drop_target(), next_drag.is_drop_target());
                }
            }
        }
        self.tracker.sync(store, changes, on_transition);
    }

    /// Whether any live node is draggable or has an active `DragStart`/`DragEnd` listener.
    #[inline]
    pub fn want_drag_source_listeners(&self) -> bool {
        self.draggable_count > 0
            || self.tracker.has_active_of::<DragDrop>(nativeview_abi::DragDropEvent::DragStart)
            || self.tracker.has_active_of::<DragDrop>(nativeview_abi::DragDropEvent::DragEnd)
    }
    /// Whether any live node has an active `DragMove` listener.
    #[inline] pub fn want_drag_move_listener(&self) -> bool { self.tracker.has_active_of::<DragDrop>(nativeview_abi::DragDropEvent::DragMove) }
    /// Whether any live node is a drop target (`[INV:drag-drop-zero-idle-listeners]`).
    #[inline] pub fn want_drop_target_listeners(&self) -> bool { self.drop_target_count > 0 }
    /// Whether any live node subscribes to `ScrollEvent::Snap` (lazy `scrollsnapchange` listener).
    #[inline] pub fn want_scroll_snap_listener(&self) -> bool { self.tracker.has_active_of::<Scroll>(nativeview_abi::ScrollEvent::Snap) }
    /// Whether any live node subscribes to `ScrollEvent::Prepare`.
    #[inline] pub fn want_scroll_prepare_listener(&self) -> bool { self.tracker.has_active_of::<Scroll>(nativeview_abi::ScrollEvent::Prepare) }
    /// Whether `id` subscribes to `LayoutEvent::Layout` or `LayoutEvent::Resize`.
    #[inline] pub fn listens_any_layout(&self, id: NodeId) -> bool { let s = self.tracker.listeners_of::<Layout>(id); s.contains(nativeview_abi::LayoutEvent::Layout) || s.contains(nativeview_abi::LayoutEvent::Resize) }
    /// Number of unique live non-root nodes subscribed to `LayoutEvent::{Layout, Resize}`.
    #[inline]
    pub fn non_root_layout_listener_count(&self) -> u32 {
        let l = self.tracker.active_count_of::<Layout>(nativeview_abi::LayoutEvent::Layout).saturating_sub(u32::from(self.listens::<Layout>(NodeId::ROOT, nativeview_abi::LayoutEvent::Layout)));
        let r = self.tracker.active_count_of::<Layout>(nativeview_abi::LayoutEvent::Resize).saturating_sub(u32::from(self.listens::<Layout>(NodeId::ROOT, nativeview_abi::LayoutEvent::Resize)));
        l.max(r)
    }
    /// Whether any live non-root node subscribes to `LayoutEvent::{Layout, Resize}` (lazy `ResizeObserver`).
    #[inline] pub fn want_layout_observer(&self) -> bool { self.non_root_layout_listener_count() > 0 }
    /// Whether any live node subscribes to `LayoutEvent::Visibility` (lazy `IntersectionObserver`).
    #[inline] pub fn want_visibility_observer(&self) -> bool { self.tracker.has_active_of::<Layout>(nativeview_abi::LayoutEvent::Visibility) }
    /// Whether any live node subscribes to `InteractionEvent::Paste` (lazy `paste` listener).
    #[inline] pub fn want_paste_listener(&self) -> bool { self.tracker.has_active_of::<Interaction>(InteractionEvent::Paste) }

    /// Clears all tracked subscriptions, node-kind flags, drag payloads, and counters.
    pub fn reset(&mut self) {
        self.tracker.reset();
        self.node_kinds.fill(0);
        self.drag_meta.fill(DragNodeMeta::EMPTY);
        self.drag_payloads.clear();
        self.contributed_drag_payloads.clear();
        self.value_control_count = 0; self.capture_count = 0; self.global_key_target_count = 0;
        self.keep_focus_count = 0; self.keyboard_dismiss_scroll_count = 0; self.until_found_count = 0;
        self.draggable_count = 0; self.drop_target_count = 0; self.app_default_prevented = false;
        self.wheel_nodes.clear();
    }
}

/// Returns `true` if `id` or any ancestor up to the root has `Interaction::disabled() == true`.
pub fn is_ancestor_disabled(store: &NodeStore, id: NodeId) -> bool {
    let mut cur = Some(id);
    for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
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
    chain: impl Iterator<Item = (NodeId, bool, bool)> + Clone,
) -> Option<usize> {
    if chain
        .clone()
        .any(|(id, dom_disabled, _)| dom_disabled || st.is_disabled(id))
    {
        return None;
    }
    chain.into_iter().position(|(id, _, has_dom_capture)| st.has_capture_primary(id) || has_dom_capture)
}

/// Resolves `(target_id, extra_flags)` for a `PointerDown` event:
/// - During active pointer capture, chorded non-primary `pointerdown` routes directly to `cap_id`
///   with `CAPTURE | NO_BUBBLE`, gated strictly on `cap_id`'s direct `PointerDown` listener.
/// - Otherwise gates on any ancestor listener in `chain_ids` and flags `CAPTURE` when primary
///   capture was just acquired.
pub fn resolve_pointerdown_dispatch(
    st: &WebEventState,
    mut chain_ids: impl Iterator<Item = NodeId> + Clone,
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
    let target_id = chain_ids.clone().next()?;
    let listens = chain_ids.any(|id| st.listens::<Interaction>(id, InteractionEvent::PointerDown));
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

/// Resolves the target [`NodeId`] for a non-bubbling W3C `focus` / `blur` event from an
/// innermost-first `data-nv-id` chain. Only the owning target node (`chain.first()`) receives
/// `Focus` / `Blur`, matching `ReactiveSurface` and every native host.
#[inline]
pub fn resolve_focus_dispatch(
    st: &WebEventState,
    mut chain_ids: impl Iterator<Item = NodeId>,
    event: InteractionEvent,
) -> Option<NodeId> {
    let target_id = chain_ids.next()?;
    st.listens::<Interaction>(target_id, event).then_some(target_id)
}

/// Resolves the target [`NodeId`] for a non-bubbling DOM `scroll` / `scrollsnapchange` / `prepare`
/// event from an innermost-first `data-nv-id` chain. Only the owning target node (`chain.first()`)
/// matches, preventing nested inner scrollers from misattributing events to outer ancestors, and
/// any disabled target or ancestor suppresses dispatch.
#[inline]
pub fn resolve_scroll_dispatch(
    st: &WebEventState,
    mut chain_ids: impl Iterator<Item = NodeId>,
    kind: nativeview_abi::ScrollEvent,
) -> Option<NodeId> {
    let target_id = chain_ids.next()?;
    if st.is_disabled(target_id) || chain_ids.any(|id| st.is_disabled(id)) {
        return None;
    }
    st.listens::<Scroll>(target_id, kind).then_some(target_id)
}

/// Resolves the target [`NodeId`] for a non-bubbling DOM `scrollsnapchange` (or Safari/Firefox
/// `scrollend` / debounced `scroll` fallback) event from an innermost-first `data-nv-id` chain.
#[inline]
pub fn resolve_scroll_snap_dispatch(
    st: &WebEventState,
    chain_ids: impl Iterator<Item = NodeId>,
) -> Option<NodeId> {
    resolve_scroll_dispatch(st, chain_ids, nativeview_abi::ScrollEvent::Snap)
}

/// Resolves the target [`NodeId`] for a non-bubbling `ScrollEvent::Prepare` event from an
/// innermost-first `data-nv-id` chain.
#[inline]
pub fn resolve_scroll_prepare_dispatch(
    st: &WebEventState,
    chain_ids: impl Iterator<Item = NodeId>,
) -> Option<NodeId> {
    resolve_scroll_dispatch(st, chain_ids, nativeview_abi::ScrollEvent::Prepare)
}

/// Returns `true` when an `<a href="...">` explicitly opts out of client-side SPA interception
/// via `data-nv-hard-nav="true"`.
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

/// How `attach_click` handles a click inside an owned `<a href>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorClickDisposition {
    /// Browser-only nav (Cmd/Ctrl/Shift/Alt, non-primary, `target != _self`, `download`, hard-nav).
    BrowserOnly,
    /// Same-origin SPA anchor click: call `preventDefault()` and emit `Press`.
    InterceptAndPress,
    /// Native browser nav (cross-origin / non-HTTP / non-Press `#hash`) without `preventDefault()`.
    BrowserAndPress,
}

/// Pure click disposition for a target inside an owned `<a href="...">`.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn resolve_anchor_click(
    button: i16, meta: bool, ctrl: bool, shift: bool, alt: bool,
    hard_nav: Option<&str>, target: Option<&str>, download: bool,
    href: Option<&str>, page_origin: Option<&str>, anchor_contains_press: bool,
) -> AnchorClickDisposition {
    if is_hard_nav_anchor(hard_nav)
        || !should_intercept_anchor_click(button, meta, ctrl, shift, alt, target, download)
    {
        return AnchorClickDisposition::BrowserOnly;
    }
    if is_same_origin_http_href(href, page_origin)
        && (!is_same_page_hash_href(href) || anchor_contains_press)
    {
        AnchorClickDisposition::InterceptAndPress
    } else {
        AnchorClickDisposition::BrowserAndPress
    }
}

pub(crate) fn notify_event(on_event: &Rc<RefCell<Option<RenderCallback>>>) {
    let cb = on_event.borrow().clone();
    if let Some(cb) = cb {
        cb();
    }
}
