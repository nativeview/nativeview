//! Lazy, re-entrancy-safe `devicePixelRatio` watcher for mounted Web `<canvas>` elements.
//!
//! Arms a single re-arming `matchMedia("(resolution: <dpr>dppx)")` + `resize` DPR-transition
//! listener per [`CanvasWebSystem`] instance strictly while at least one `<canvas>` is mounted
//! (zero idle listeners on pages with zero canvases), repaints all connected canvases on DPR
//! change without holding any `RefCell` borrow across user paint callbacks, and reuses
//! [`nve_host_services::ReentrantSlotSlab`] so active JS `Closure` generations are never dropped
//! while on the call stack even across re-entrant unmount + synchronous remount sequences.

#[cfg(any(target_arch = "wasm32", test))]
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(any(target_arch = "wasm32", test))]
use nve_host_services::ReentrantSlotSlab;
#[cfg(any(target_arch = "wasm32", test))]
use nve_store::NodeId;

static NEXT_TRACKER_ID: AtomicU64 = AtomicU64::new(1);

/// Pure state-machine tracking mounted canvas nodes and lazy watcher arm/disarm transitions.
/// Shared by both `wasm32` DOM tracking and native unit tests.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug)]
pub(crate) struct DprTrackingState<T> {
    nodes: HashMap<NodeId, T>,
    armed: bool,
}

#[cfg(any(target_arch = "wasm32", test))]
impl<T> Default for DprTrackingState<T> {
    fn default() -> Self {
        Self {
            nodes: HashMap::new(),
            armed: false,
        }
    }
}

/// Transition reported by [`DprTrackingState`] mutations so callers arm/disarm OS/JS listeners.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatcherTransition {
    None,
    Arm,
    Disarm,
}

#[cfg(any(target_arch = "wasm32", test))]
impl<T> DprTrackingState<T> {
    #[cfg(test)]
    pub(crate) fn upsert(&mut self, node: NodeId, entry: T) -> WatcherTransition {
        self.upsert_replacing(node, entry).0
    }

    pub(crate) fn upsert_replacing(&mut self, node: NodeId, entry: T) -> (WatcherTransition, Option<T>) {
        let prev = self.nodes.insert(node, entry);
        let transition = if !self.armed {
            self.armed = true;
            WatcherTransition::Arm
        } else {
            WatcherTransition::None
        };
        (transition, prev)
    }

    #[cfg(test)]
    pub(crate) fn remove(&mut self, node: NodeId) -> WatcherTransition {
        self.remove_entry(node).0
    }

    pub(crate) fn remove_entry(&mut self, node: NodeId) -> (WatcherTransition, Option<T>) {
        let removed = self.nodes.remove(&node);
        let transition = if self.armed && self.nodes.is_empty() {
            self.armed = false;
            WatcherTransition::Disarm
        } else {
            WatcherTransition::None
        };
        (transition, removed)
    }

    #[cfg(test)]
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&NodeId, &mut T) -> bool) -> WatcherTransition {
        self.nodes.retain(|id, entry| keep(id, entry));
        if self.armed && self.nodes.is_empty() {
            self.armed = false;
            WatcherTransition::Disarm
        } else {
            WatcherTransition::None
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn retain_pruned(
        &mut self,
        mut keep: impl FnMut(&NodeId, &mut T) -> bool,
    ) -> (WatcherTransition, Vec<T>) {
        let mut pruned = Vec::new();
        let mut removed_ids = Vec::new();
        for (id, entry) in &mut self.nodes {
            if !keep(id, entry) {
                removed_ids.push(*id);
            }
        }
        for id in removed_ids {
            if let Some(entry) = self.nodes.remove(&id) {
                pruned.push(entry);
            }
        }
        let transition = if self.armed && self.nodes.is_empty() {
            self.armed = false;
            WatcherTransition::Disarm
        } else {
            WatcherTransition::None
        };
        (transition, pruned)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn get_mut(&mut self, node: NodeId) -> Option<&mut T> {
        self.nodes.get_mut(&node)
    }

    pub(crate) fn clear(&mut self) -> WatcherTransition {
        self.nodes.clear();
        if self.armed {
            self.armed = false;
            WatcherTransition::Disarm
        } else {
            WatcherTransition::None
        }
    }

    #[inline]
    pub(crate) fn is_armed(&self) -> bool {
        self.armed
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&NodeId, &T)> {
        self.nodes.iter()
    }
}

/// Platform-agnostic coordinator pairing per-system [`DprTrackingState`] with a
/// [`ReentrantSlotSlab`] for JS listener closures so both `wasm32` and native regression tests
/// execute the exact same generation-tracked re-entrancy and deferred-reap logic.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) struct DprWatcherCore<M, T, C> {
    systems: HashMap<u64, (M, DprTrackingState<T>)>,
    slab: ReentrantSlotSlab<u64, C>,
}

#[cfg(any(target_arch = "wasm32", test))]
impl<M: Default, T, C> DprWatcherCore<M, T, C> {
    pub(crate) fn new() -> Self {
        Self {
            systems: HashMap::new(),
            slab: ReentrantSlotSlab::new(),
        }
    }

    #[must_use]
    pub(crate) fn reap_deferred(&mut self) -> Vec<C> {
        self.slab.reap_deferred()
    }

    /// Tracks `node`, creating the system with `M::default()` on first use; `update_meta` may
    /// refine the per-system metadata on every mount.
    #[cfg(test)]
    pub(crate) fn upsert(
        &mut self,
        system_id: u64,
        update_meta: impl FnOnce(&mut M),
        node: NodeId,
        entry: T,
    ) -> WatcherTransition {
        self.upsert_entry(system_id, update_meta, node, entry).0
    }

    /// Same as [`Self::upsert`], also returning any previously tracked entry for `node` so callers
    /// can unobserve replaced DOM elements.
    pub(crate) fn upsert_entry(
        &mut self,
        system_id: u64,
        update_meta: impl FnOnce(&mut M),
        node: NodeId,
        entry: T,
    ) -> (WatcherTransition, Option<T>) {
        let (meta, state) = self.systems.entry(system_id).or_default();
        update_meta(meta);
        state.upsert_replacing(node, entry)
    }

    /// Retires the system's closure when `transition` is the last-node `Disarm`; returns whether
    /// it disarmed plus inactive closures to drop outside any borrow.
    fn disarm_on(&mut self, transition: WatcherTransition, system_id: u64) -> (bool, Vec<C>) {
        if transition == WatcherTransition::Disarm {
            (true, self.slab.remove_or_defer(system_id))
        } else {
            (false, Vec::new())
        }
    }

    /// Commits a newly armed closure into [`ReentrantSlotSlab`] if `system_id` is still armed;
    /// otherwise instructs the caller to immediately unwatch and drop the closure outside borrows.
    #[must_use]
    pub(crate) fn commit_armed_closure(&mut self, system_id: u64, closure: C) -> (bool, Vec<C>) {
        if self
            .systems
            .get(&system_id)
            .is_some_and(|(_, state)| state.is_armed())
        {
            (false, self.slab.insert(system_id, closure))
        } else {
            (true, vec![closure])
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn untrack(&mut self, system_id: u64, node: NodeId) -> (bool, Vec<C>) {
        let (disarmed, evicted, _) = self.untrack_entry(system_id, node);
        (disarmed, evicted)
    }

    #[must_use]
    pub(crate) fn untrack_entry(&mut self, system_id: u64, node: NodeId) -> (bool, Vec<C>, Option<T>) {
        let (transition, removed) = self
            .systems
            .get_mut(&system_id)
            .map_or((WatcherTransition::None, None), |(_, state)| state.remove_entry(node));
        let (disarmed, evicted) = self.disarm_on(transition, system_id);
        (disarmed, evicted, removed)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn get_entry_mut(&mut self, system_id: u64, node: NodeId) -> Option<&mut T> {
        self.systems.get_mut(&system_id)?.1.get_mut(node)
    }

    #[must_use]
    pub(crate) fn clear_system(&mut self, system_id: u64) -> (bool, Vec<C>) {
        let transition = self
            .systems
            .get_mut(&system_id)
            .map_or(WatcherTransition::None, |(_, state)| state.clear());
        self.disarm_on(transition, system_id)
    }

    #[must_use]
    pub(crate) fn dispose_system(&mut self, system_id: u64) -> Vec<C> {
        let _ = self.systems.remove(&system_id);
        self.slab.remove_or_defer(system_id)
    }

    #[inline]
    pub(crate) fn enter(&mut self, system_id: u64) {
        self.slab.enter(system_id);
    }

    #[inline]
    pub(crate) fn leave(&mut self, system_id: u64) -> bool {
        self.slab.leave(system_id, false)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn retain_and_snapshot<S>(
        &mut self,
        system_id: u64,
        keep: impl FnMut(&NodeId, &mut T) -> bool,
        mut map_entry: impl FnMut(&NodeId, &T) -> S,
    ) -> RetainSnapshot<M, S, C, T>
    where
        M: Clone,
    {
        let Some((meta, state)) = self.systems.get_mut(&system_id) else {
            return RetainSnapshot {
                disarmed: false,
                evicted: Vec::new(),
                pruned: Vec::new(),
                snapshot: None,
            };
        };
        let (transition, pruned) = state.retain_pruned(keep);
        let snapshot = (transition != WatcherTransition::Disarm)
            .then(|| (meta.clone(), state.iter().map(|(n, e)| map_entry(n, e)).collect()));
        let (disarmed, evicted) = self.disarm_on(transition, system_id);
        RetainSnapshot { disarmed, evicted, pruned, snapshot }
    }

    #[cfg(test)]
    pub(crate) fn slab_len(&self) -> usize {
        self.slab.len()
    }

    #[cfg(test)]
    pub(crate) fn is_armed(&self, system_id: u64) -> bool {
        self.systems
            .get(&system_id)
            .is_some_and(|(_, state)| state.is_armed())
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn counts(&self) -> (usize, usize) {
        let mut tracked_canvases = 0usize;
        let mut armed_systems = 0usize;
        for (_, state) in self.systems.values() {
            tracked_canvases += state.len();
            if state.is_armed() {
                armed_systems += 1;
            }
        }
        (tracked_canvases, armed_systems)
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) struct RetainSnapshot<M, S, C, T> {
    pub(crate) disarmed: bool,
    pub(crate) evicted: Vec<C>,
    pub(crate) pruned: Vec<T>,
    pub(crate) snapshot: Option<(M, Vec<S>)>,
}

/// Whether a resize-observer tick should repaint a canvas given its last painted `(w, h, dpr)`
/// and current `(w, h, dpr)` (ignoring sub-quarter-pixel CSS layout jitter).
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn needs_resize_repaint(prev: Option<(f64, f64, f64)>, cur: (f64, f64, f64)) -> bool {
    let Some((pw, ph, pdpr)) = prev else {
        return true;
    };
    (pw - cur.0).abs() > 0.25 || (ph - cur.1).abs() > 0.25 || (pdpr - cur.2).abs() > f64::EPSILON
}

/// Snapshot of live canvas DPR watcher counts for leak regression assertions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CanvasDprWatcherCounts {
    pub tracked_canvases: usize,
    pub armed_systems: usize,
    pub js_watchers: usize,
}

/// RAII handle owned by [`crate::CanvasWebSystem`] via `Arc` so cloning shares one live tracker
/// and dropping the last clone disposes its JS DPR watcher cleanly.
#[derive(Debug)]
pub(crate) struct CanvasDprTracker {
    id: u64,
}

impl CanvasDprTracker {
    pub(crate) fn new() -> Self {
        Self {
            id: NEXT_TRACKER_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn dispose(&self) {
        #[cfg(target_arch = "wasm32")]
        wasm::dispose_system(self.id);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = self.id;
    }
}

impl Drop for CanvasDprTracker {
    fn drop(&mut self) {
        self.dispose();
    }
}

#[cfg(target_arch = "wasm32")]
#[path = "dpr_watcher_wasm.rs"]
pub(crate) mod wasm;

pub(crate) fn debug_watcher_counts() -> CanvasDprWatcherCounts {
    #[cfg(target_arch = "wasm32")]
    {
        wasm::debug_counts()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        CanvasDprWatcherCounts::default()
    }
}

pub(crate) fn debug_dpr_mql_fire_count() -> u32 {
    #[cfg(target_arch = "wasm32")]
    {
        wasm::debug_dpr_mql_fire_count()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0
    }
}

#[cfg(test)]
#[path = "dpr_watcher_tests.rs"]
mod tests;
