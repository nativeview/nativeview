//! Cross-target per-node `LayoutEvent::Layout` / `LayoutEvent::Resize` observation tracker and
//! sub-pixel hysteresis filter.
//!
//! Keeps all listener-diffing, retag swap, unmount cleanup, lazy `0 -> 1` / `1 -> 0` observer
//! lifecycle, and `0.25px` fractional-DPI hysteresis in pure Rust so it is shared identically
//! between native unit tests and the `wasm32` [`web_sys::ResizeObserver`] driver.

use nativeview_abi::hash::HashMap;
use nativeview_abi::{EventSet, LayoutEvent, NodeId};
use nativeview_store::{ChangeSet, NodeStore, NvTable};
use nativeview_tables::tables::Layout;

use crate::events::WebEventState;

/// Sub-pixel hysteresis threshold in CSS/logical pixels shared with [`nativeview_layout`]:
/// subsequent observations with `|new_w - old_w| < 0.25 && |new_h - old_h| < 0.25` are suppressed
/// so fractional DPI never oscillates. The initial measurement for a newly observed node always emits.
pub const LAYOUT_HYSTERESIS_PX: f32 = nativeview_layout::LAYOUT_HYSTERESIS_PX;

/// Sanitizes a raw `(width, height)` measurement: rejects non-finite values and clamps negative
/// dimensions to `0.0`.
#[inline]
pub fn sanitize_layout_size(width: f32, height: f32) -> Option<(f32, f32)> {
    (width.is_finite() && height.is_finite()).then(|| (width.max(0.0), height.max(0.0)))
}

/// Sanitizes a raw `(x, y)` origin, replacing non-finite values with `0.0`.
#[inline]
pub fn sanitize_layout_origin(x: f32, y: f32) -> (f32, f32) {
    (if x.is_finite() { x } else { 0.0 }, if y.is_finite() { y } else { 0.0 })
}

/// Returns `true` when `next` should be emitted given the previously emitted `(width, height)` or `(x, y)` in `last`.
#[inline]
pub fn should_emit_layout_size(last: Option<(f32, f32)>, next: (f32, f32)) -> bool {
    match last {
        None => true,
        Some((old_w, old_h)) => {
            (next.0 - old_w).abs() >= LAYOUT_HYSTERESIS_PX
                || (next.1 - old_h).abs() >= LAYOUT_HYSTERESIS_PX
        }
    }
}

/// Platform adapter implemented by the `wasm32` `ResizeObserver` driver (and native test mocks).
pub(crate) trait LayoutObserverOps {
    type Element;

    fn same_element(&self, a: &Self::Element, b: &Self::Element) -> bool;
    fn ensure_observer(&mut self) -> bool;
    fn disconnect_observer(&mut self);
    fn observe(&mut self, id: NodeId, el: &Self::Element);
    fn unobserve(&mut self, id: NodeId, el: &Self::Element);
}

pub(crate) struct ObservedNode<E> {
    pub(crate) el: E,
    pub(crate) last_size: Option<(f32, f32)>,
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) last_origin: Option<(f32, f32)>,
    pub(crate) listeners: EventSet<LayoutEvent>,
}

/// Pure observation map tracking which live non-root nodes are currently observed and their last
/// emitted `(width, height)` for hysteresis deduplication.
pub(crate) struct LayoutObservationMap<E> {
    entries: HashMap<NodeId, ObservedNode<E>>,
}

impl<E> Default for LayoutObservationMap<E> {
    fn default() -> Self {
        Self {
            entries: HashMap::default(),
        }
    }
}

impl<E> LayoutObservationMap<E> {
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn get(&self, id: NodeId) -> Option<&ObservedNode<E>> {
        self.entries.get(&id)
    }

    /// Evaluates `(width, height)` for an observed `id` against sub-pixel hysteresis, updating the
    /// cached last-emitted size and returning `Some((w, h))` iff the measurement should be emitted.
    pub(crate) fn record_measurement(&mut self, id: NodeId, width: f32, height: f32) -> Option<(f32, f32)> {
        let next = sanitize_layout_size(width, height)?;
        let entry = self.entries.get_mut(&id)?;
        if !should_emit_layout_size(entry.last_size, next) {
            return None;
        }
        entry.last_size = Some(next);
        Some(next)
    }

    /// Every node that subscribes to its position, once it has been measured.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn positioned(&self) -> impl Iterator<Item = (NodeId, &E, (f32, f32))> {
        self.entries.iter().filter_map(|(&id, entry)| {
            let size = entry.last_size.filter(|_| entry.listeners.contains(LayoutEvent::Layout))?;
            Some((id, &entry.el, size))
        })
    }

    /// Evaluates the origin of an observed `id` against sub-pixel hysteresis, like
    /// [`Self::record_measurement`] does for its size: `Some((x, y))` iff the node moved.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn record_origin(&mut self, id: NodeId, x: f32, y: f32) -> Option<(f32, f32)> {
        let next = sanitize_layout_origin(x, y);
        let entry = self.entries.get_mut(&id)?;
        if !should_emit_layout_size(entry.last_origin, next) {
            return None;
        }
        entry.last_origin = Some(next);
        Some(next)
    }

    /// Reconciles observed non-root DOM elements against `changes`, `state`, and `retagged` nodes.
    ///
    /// Lazily activates `ops` only when at least one live non-root element is actually observed,
    /// and immediately disconnects `ops` when the observed set becomes empty.
    pub(crate) fn sync<O: LayoutObserverOps<Element = E>>(
        &mut self,
        ops: &mut O,
        store: &NodeStore,
        changes: &ChangeSet,
        state: &WebEventState,
        retagged: &[NodeId],
        live_elements: &HashMap<NodeId, E>,
    ) where
        E: Clone,
    {
        if !state.want_layout_observer() {
            if !self.entries.is_empty() {
                self.clear(ops);
            } else {
                ops.disconnect_observer();
            }
            return;
        }

        let was_empty = self.entries.is_empty();

        // 1. Unobserve removed nodes and nodes whose `Layout` table detached.
        for &id in &changes.removed {
            self.unobserve_id(ops, id);
        }
        if let Some(tc) = changes.table(Layout::slot()) {
            for &id in &tc.detached {
                self.unobserve_id(ops, id);
            }
            for &id in &tc.nodes {
                self.sync_candidate(ops, store, state, id, live_elements);
            }
        }

        // 2. Observe newly created subscribing nodes.
        for &id in &changes.created {
            self.sync_candidate(ops, store, state, id, live_elements);
        }

        // 3. Swap observed DOM elements on retag (`div <-> span` or plugin tag transitions).
        for &id in retagged {
            self.sync_candidate(ops, store, state, id, live_elements);
        }

        // 4. Cold-start fallback: if subscribers already existed in `live_elements` prior to this
        //    commit without appearing in `changes` (e.g. post-hydration adoption), seed them once.
        if was_empty && self.entries.len() < state.non_root_layout_listener_count() as usize {
            for (&id, el) in live_elements {
                if id != NodeId::ROOT && store.is_live(id) && state.listens_any_layout(id) {
                    let listeners = state.tracker.listeners_of::<Layout>(id);
                    self.observe_element(ops, id, el.clone(), listeners);
                }
            }
        }

        if self.entries.is_empty() {
            ops.disconnect_observer();
        }
    }

    /// Unobserves every tracked element, clears cached sizes, and disconnects the underlying observer.
    pub(crate) fn clear<O: LayoutObserverOps<Element = E>>(&mut self, ops: &mut O) {
        for (id, entry) in self.entries.drain() {
            ops.unobserve(id, &entry.el);
        }
        ops.disconnect_observer();
    }

    fn sync_candidate<O: LayoutObserverOps<Element = E>>(
        &mut self,
        ops: &mut O,
        store: &NodeStore,
        state: &WebEventState,
        id: NodeId,
        live_elements: &HashMap<NodeId, E>,
    ) where
        E: Clone,
    {
        if id == NodeId::ROOT {
            return;
        }
        if store.is_live(id) && state.listens_any_layout(id) {
            let listeners = state.tracker.listeners_of::<Layout>(id);
            if let Some(el) = live_elements.get(&id).cloned() {
                self.observe_element(ops, id, el, listeners);
            } else {
                self.unobserve_id(ops, id);
            }
        } else {
            self.unobserve_id(ops, id);
        }
    }

    fn observe_element<O: LayoutObserverOps<Element = E>>(
        &mut self,
        ops: &mut O,
        id: NodeId,
        el: E,
        listeners: EventSet<LayoutEvent>,
    ) {
        if let Some(existing) = self.entries.get_mut(&id) {
            let added_bits = listeners.raw() & !existing.listeners.raw();
            existing.listeners = listeners;
            if ops.same_element(&existing.el, &el) {
                // If a new layout event kind (`Layout` or `Resize`) was added while the other
                // was already active, re-arm observation so the new listener receives an initial emit.
                if added_bits != 0 {
                    existing.last_size = None;
                    ops.unobserve(id, &existing.el);
                    if ops.ensure_observer() {
                        ops.observe(id, &existing.el);
                    } else {
                        self.entries.remove(&id);
                    }
                }
                return;
            }
            // Element was retagged in place: unobserve the old DOM element and observe the fresh
            // one while keeping `last_size` (unless a new listener kind was also added).
            if added_bits != 0 {
                existing.last_size = None;
            }
            ops.unobserve(id, &existing.el);
            if ops.ensure_observer() {
                ops.observe(id, &el);
                existing.el = el;
            } else {
                self.entries.remove(&id);
            }
            return;
        }
        if !ops.ensure_observer() {
            return;
        }
        ops.observe(id, &el);
        self.entries.insert(
            id,
            ObservedNode {
                el,
                last_size: None,
                #[cfg(any(target_arch = "wasm32", test))]
                last_origin: None,
                listeners,
            },
        );
    }

    fn unobserve_id<O: LayoutObserverOps<Element = E>>(&mut self, ops: &mut O, id: NodeId) {
        if let Some(entry) = self.entries.remove(&id) {
            ops.unobserve(id, &entry.el);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_abi::EventSet;
    use nativeview_tables::tables::register_core_tables;

    #[derive(Default)]
    struct MockOps {
        active: bool,
        created_count: usize,
        disconnected_count: usize,
        observed: Vec<(NodeId, u32)>,
        unobserved: Vec<(NodeId, u32)>,
    }

    impl LayoutObserverOps for MockOps {
        type Element = u32;

        fn same_element(&self, a: &u32, b: &u32) -> bool {
            a == b
        }

        fn ensure_observer(&mut self) -> bool {
            if !self.active {
                self.active = true;
                self.created_count += 1;
            }
            true
        }

        fn disconnect_observer(&mut self) {
            if self.active {
                self.active = false;
                self.disconnected_count += 1;
            }
        }

        fn observe(&mut self, id: NodeId, el: &u32) {
            self.observed.push((id, *el));
        }

        fn unobserve(&mut self, id: NodeId, el: &u32) {
            self.unobserved.push((id, *el));
        }
    }

    fn sync_step(
        map: &mut LayoutObservationMap<u32>,
        ops: &mut MockOps,
        store: &NodeStore,
        changes: &ChangeSet,
        state: &mut WebEventState,
        retagged: &[NodeId],
        elements: &HashMap<NodeId, u32>,
    ) {
        state.sync(store, changes, |_, _, _| {});
        map.sync(ops, store, changes, state, retagged, elements);
    }

    #[test]
    fn hysteresis_initial_always_emits_and_filters_subpixel_jitter() {
        assert!(should_emit_layout_size(None, (0.0, 0.0)));
        assert!(should_emit_layout_size(None, (120.0, 44.0)));
        assert!(!should_emit_layout_size(Some((120.0, 44.0)), (120.24, 43.76)));
        assert!(should_emit_layout_size(Some((120.0, 44.0)), (120.25, 44.0)));
        assert!(should_emit_layout_size(Some((120.0, 44.0)), (120.0, 44.25)));
        assert_eq!(sanitize_layout_size(f32::NAN, 10.0), None);
        assert_eq!(sanitize_layout_size(10.0, f32::INFINITY), None);
        assert_eq!(sanitize_layout_size(-5.0, 12.5), Some((0.0, 12.5)));
        assert_eq!(sanitize_layout_origin(f32::NAN, -8.0), (0.0, -8.0));

        // Cumulative drift from the last emitted size triggers once >= 0.25px.
        let mut map = LayoutObservationMap::<u32>::default();
        let mut ops = MockOps::default();
        let id = NodeId::from_raw(2).expect("valid NodeId");
        map.observe_element(&mut ops, id, 10, EventSet::one(LayoutEvent::Layout));
        assert_eq!(map.record_measurement(id, 100.0, 50.0), Some((100.0, 50.0)));
        assert_eq!(map.record_measurement(id, 100.10, 50.05), None);
        assert_eq!(map.record_measurement(id, 100.20, 50.10), None);
        assert_eq!(map.record_measurement(id, 100.26, 50.10), Some((100.26, 50.10)));
        assert_eq!(map.record_measurement(id, 100.26, 50.20), None);
        assert_eq!(map.positioned().collect::<Vec<_>>(), vec![(id, &10, (100.26, 50.10))]);
        assert_eq!(map.record_origin(id, 12.0, 24.0), Some((12.0, 24.0)));
        assert_eq!(map.record_origin(id, 12.1, 24.1), None);
        assert_eq!(map.record_origin(id, 12.3, 24.0), Some((12.3, 24.0)));
    }

    #[test]
    fn root_only_layout_listener_keeps_observer_idle() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut state = WebEventState::new();
        let mut map = LayoutObservationMap::<u32>::default();
        let mut ops = MockOps::default();
        let mut els = HashMap::default();

        let child = {
            let mut tx = store.tx();
            let c = tx.create();
            tx.set_children(NodeId::ROOT, &[c]);
            tx.edit::<Layout>(NodeId::ROOT)
                .listeners(EventSet::one(LayoutEvent::Layout));
            tx.commit_into(&mut changes);
            c
        };
        els.insert(NodeId::ROOT, 1);
        els.insert(child, 2);

        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert!(!state.want_layout_observer(), "root-only listener must not activate per-node observer");
        assert!(!ops.active);
        assert_eq!(ops.created_count, 0);
        assert!(map.is_empty());

        // Adding a non-root subscriber activates the observer ONLY for the child, never ROOT.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(child)
                .listeners(EventSet::one(LayoutEvent::Layout));
            tx.commit_into(&mut changes);
        }
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert!(state.want_layout_observer());
        assert!(ops.active);
        assert_eq!(ops.created_count, 1);
        assert_eq!(map.len(), 1);
        assert_eq!(ops.observed, vec![(child, 2)]);

        // Removing the child listener immediately disconnects even though ROOT still listens.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(child).listeners(EventSet::EMPTY);
            tx.commit_into(&mut changes);
        }
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert!(!state.want_layout_observer());
        assert!(!ops.active);
        assert_eq!(ops.disconnected_count, 1);
        assert!(map.is_empty());
    }

    #[test]
    fn retag_detach_unmount_and_reset_cleanup() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut state = WebEventState::new();
        let mut map = LayoutObservationMap::<u32>::default();
        let mut ops = MockOps::default();
        let mut els = HashMap::default();

        let (a, b) = {
            let mut tx = store.tx();
            let a = tx.create();
            let b = tx.create();
            tx.set_children(NodeId::ROOT, &[a, b]);
            tx.edit::<Layout>(a).listeners(EventSet::one(LayoutEvent::Layout));
            tx.edit::<Layout>(b).listeners(EventSet::one(LayoutEvent::Layout));
            tx.commit_into(&mut changes);
            (a, b)
        };
        els.insert(a, 100);
        els.insert(b, 200);
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert_eq!(map.len(), 2);
        assert_eq!(ops.created_count, 1);

        // Initial measurement on `a`.
        assert_eq!(map.record_measurement(a, 180.0, 40.0), Some((180.0, 40.0)));

        // Retag `a` from element 100 -> 101: unobserves 100, observes 101, preserves hysteresis baseline.
        els.insert(a, 101);
        changes = ChangeSet::default();
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[a], &els);
        assert_eq!(ops.unobserved, vec![(a, 100)]);
        assert_eq!(ops.observed.last().copied(), Some((a, 101)));
        assert_eq!(map.record_measurement(a, 180.0, 40.0), None);
        assert_eq!(map.record_measurement(a, 240.0, 40.0), Some((240.0, 40.0)));

        // Detach `Layout` from `a`: unobserves 101, keeps observer active for `b`.
        {
            let mut tx = store.tx();
            tx.detach::<Layout>(a);
            tx.commit_into(&mut changes);
        }
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert_eq!(ops.unobserved.last().copied(), Some((a, 101)));
        assert!(ops.active);
        assert_eq!(map.len(), 1);

        // Re-subscribing `a` resets its hysteresis state so initial measurement emits again.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(a).listeners(EventSet::one(LayoutEvent::Layout));
            tx.commit_into(&mut changes);
        }
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert_eq!(map.record_measurement(a, 240.0, 40.0), Some((240.0, 40.0)));

        // Removing both nodes immediately disconnects and drops the observer.
        {
            let mut tx = store.tx();
            tx.set_children(NodeId::ROOT, &[]);
            tx.remove(a);
            tx.remove(b);
            tx.commit_into(&mut changes);
        }
        els.remove(&a);
        els.remove(&b);
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert!(!ops.active);
        assert_eq!(ops.disconnected_count, 1);
        assert!(map.is_empty());

        // Clear / reset when active immediately unobserves and disconnects.
        let c = {
            let mut tx = store.tx();
            let c = tx.create();
            tx.set_children(NodeId::ROOT, &[c]);
            tx.edit::<Layout>(c).listeners(EventSet::one(LayoutEvent::Layout));
            tx.commit_into(&mut changes);
            c
        };
        els.insert(c, 300);
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert!(ops.active);
        assert_eq!(ops.created_count, 2);

        map.clear(&mut ops);
        assert!(!ops.active);
        assert_eq!(ops.disconnected_count, 2);
        assert!(map.is_empty());
        assert_eq!(ops.unobserved.last().copied(), Some((c, 300)));

        // Partial cold-start: pre-existing live subscriber `c` + newly created subscriber `d`
        // must BOTH be observed on the cold-start sync pass.
        let d = {
            let mut tx = store.tx();
            let d = tx.create();
            tx.set_children(NodeId::ROOT, &[c, d]);
            tx.edit::<Layout>(d).listeners(EventSet::one(LayoutEvent::Layout));
            tx.commit_into(&mut changes);
            d
        };
        els.insert(d, 400);
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert!(ops.active);
        assert_eq!(map.len(), 2, "cold-start fallback must adopt pre-existing subscriber alongside newly created one");
    }

    #[test]
    fn resize_only_and_dual_subscribers_never_double_count_and_disconnect_cleanly() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut state = WebEventState::new();
        let mut map = LayoutObservationMap::<u32>::default();
        let mut ops = MockOps::default();
        let mut els = HashMap::default();

        let child = {
            let mut tx = store.tx();
            let c = tx.create();
            tx.set_children(NodeId::ROOT, &[c]);
            // ROOT listening to both Layout and Resize must keep per-node observer idle.
            tx.edit::<Layout>(NodeId::ROOT)
                .listeners(LayoutEvent::Layout | LayoutEvent::Resize);
            tx.commit_into(&mut changes);
            c
        };
        els.insert(NodeId::ROOT, 1);
        els.insert(child, 2);
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert_eq!(state.non_root_layout_listener_count(), 0);
        assert!(!state.want_layout_observer());
        assert!(!ops.active);

        // Subscribe child to Resize only -> observer activates, count == 1.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(child)
                .listeners(EventSet::one(LayoutEvent::Resize));
            tx.commit_into(&mut changes);
        }
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert_eq!(state.non_root_layout_listener_count(), 1);
        assert!(state.want_layout_observer());
        assert!(ops.active);
        assert_eq!(map.len(), 1);
        assert_eq!(map.record_measurement(child, 140.0, 48.0), Some((140.0, 48.0)));

        // Upgrade child to BOTH Layout | Resize -> count MUST remain 1 (no double counting!),
        // and adding Layout resets hysteresis baseline + re-arms observation.
        let prev_obs = ops.observed.len();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(child)
                .listeners(LayoutEvent::Layout | LayoutEvent::Resize);
            tx.commit_into(&mut changes);
        }
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert_eq!(state.non_root_layout_listener_count(), 1, "dual Layout|Resize node must not double-count");
        assert!(ops.active);
        assert_eq!(map.len(), 1);
        assert_eq!(ops.observed.len(), prev_obs + 1, "adding Layout must re-arm observation");
        assert_eq!(map.record_measurement(child, 140.0, 48.0), Some((140.0, 48.0)));

        // Drop Layout while keeping Resize -> observer stays active, count == 1.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(child)
                .listeners(EventSet::one(LayoutEvent::Resize));
            tx.commit_into(&mut changes);
        }
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert_eq!(state.non_root_layout_listener_count(), 1);
        assert!(ops.active);
        assert_eq!(map.len(), 1);

        // Drop Resize -> total non-root observers drop to 0 and observer immediately disconnects.
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(child).listeners(EventSet::EMPTY);
            tx.commit_into(&mut changes);
        }
        sync_step(&mut map, &mut ops, &store, &changes, &mut state, &[], &els);
        assert_eq!(state.non_root_layout_listener_count(), 0);
        assert!(!state.want_layout_observer());
        assert!(!ops.active);
        assert_eq!(ops.disconnected_count, 1);
        assert!(map.is_empty());
    }
}
