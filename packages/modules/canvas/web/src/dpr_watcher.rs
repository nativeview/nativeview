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
    pub(crate) fn upsert(&mut self, node: NodeId, entry: T) -> WatcherTransition {
        self.nodes.insert(node, entry);
        if !self.armed {
            self.armed = true;
            WatcherTransition::Arm
        } else {
            WatcherTransition::None
        }
    }

    pub(crate) fn remove(&mut self, node: NodeId) -> WatcherTransition {
        self.nodes.remove(&node);
        if self.armed && self.nodes.is_empty() {
            self.armed = false;
            WatcherTransition::Disarm
        } else {
            WatcherTransition::None
        }
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&NodeId, &mut T) -> bool) -> WatcherTransition {
        self.nodes.retain(|id, entry| keep(id, entry));
        if self.armed && self.nodes.is_empty() {
            self.armed = false;
            WatcherTransition::Disarm
        } else {
            WatcherTransition::None
        }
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
impl<M, T, C> DprWatcherCore<M, T, C> {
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

    pub(crate) fn upsert(
        &mut self,
        system_id: u64,
        init_meta: impl FnOnce() -> M,
        update_meta: impl FnOnce(&mut M),
        node: NodeId,
        entry: T,
    ) -> WatcherTransition {
        let (meta, state) = self
            .systems
            .entry(system_id)
            .or_insert_with(|| (init_meta(), DprTrackingState::default()));
        update_meta(meta);
        state.upsert(node, entry)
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

    #[must_use]
    pub(crate) fn untrack(&mut self, system_id: u64, node: NodeId) -> (bool, Vec<C>) {
        let disarmed = self
            .systems
            .get_mut(&system_id)
            .is_some_and(|(_, state)| state.remove(node) == WatcherTransition::Disarm);
        let evicted = if disarmed {
            self.slab.remove_or_defer(system_id)
        } else {
            Vec::new()
        };
        (disarmed, evicted)
    }

    #[must_use]
    pub(crate) fn clear_system(&mut self, system_id: u64) -> (bool, Vec<C>) {
        let disarmed = self
            .systems
            .get_mut(&system_id)
            .is_some_and(|(_, state)| state.clear() == WatcherTransition::Disarm);
        let evicted = if disarmed {
            self.slab.remove_or_defer(system_id)
        } else {
            Vec::new()
        };
        (disarmed, evicted)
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
        clone_meta: impl FnOnce(&M) -> M,
        mut map_entry: impl FnMut(&NodeId, &T) -> S,
    ) -> RetainSnapshot<M, S, C> {
        let Some((meta, state)) = self.systems.get_mut(&system_id) else {
            return RetainSnapshot {
                disarmed: false,
                evicted: Vec::new(),
                snapshot: None,
            };
        };
        if state.retain(keep) == WatcherTransition::Disarm {
            let evicted = self.slab.remove_or_defer(system_id);
            return RetainSnapshot {
                disarmed: true,
                evicted,
                snapshot: None,
            };
        }
        let items = state.iter().map(|(n, e)| map_entry(n, e)).collect();
        RetainSnapshot {
            disarmed: false,
            evicted: Vec::new(),
            snapshot: Some((clone_meta(meta), items)),
        }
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
pub(crate) struct RetainSnapshot<M, S, C> {
    pub(crate) disarmed: bool,
    pub(crate) evicted: Vec<C>,
    pub(crate) snapshot: Option<(M, Vec<S>)>,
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
pub(crate) mod wasm {
    use std::cell::{Cell, RefCell};

    use nve_canvas::{DirectCanvasRegistry, DrawList};
    use nve_store::NodeId;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;

    use super::{CanvasDprWatcherCounts, DprWatcherCore, WatcherTransition};
    use crate::painter::{paint_canvas_element, MountedCanvasGeometry};

    #[wasm_bindgen(inline_js = "
    const watchers = new Map();
    let dprMqlFires = 0;

    function currentDpr() {
      if (typeof window === 'undefined') return 1.0;
      const d = Number(window.devicePixelRatio);
      return Number.isFinite(d) && d > 0 ? d : 1.0;
    }

    export function nve_web_canvas_watch_dpr(id, onChange) {
      if (typeof window === 'undefined') return;
      nve_web_canvas_unwatch_dpr(id);
      const entry = {
        disposed: false,
        dprMql: null,
        lastDpr: currentDpr(),
        onDprMqlChange: null,
        onResize: null,
      };
      const armDpr = () => {
        if (entry.dprMql && entry.onDprMqlChange) {
          try { entry.dprMql.removeEventListener('change', entry.onDprMqlChange); } catch (_) {}
          entry.dprMql = null;
        }
        if (entry.disposed || typeof window.matchMedia !== 'function') return;
        const dpr = currentDpr();
        entry.lastDpr = dpr;
        try {
          const mql = window.matchMedia(`(resolution: ${dpr}dppx)`);
          if (typeof mql.addEventListener === 'function') {
            mql.addEventListener('change', onDprMqlChange);
            entry.dprMql = mql;
          }
        } catch (_) {}
      };
      const handleTransition = () => {
        if (entry.disposed) return;
        armDpr();
        try { onChange(); } catch (_) {}
      };
      const onDprMqlChange = () => {
        if (entry.disposed) return;
        dprMqlFires += 1;
        handleTransition();
      };
      entry.onDprMqlChange = onDprMqlChange;
      const onResize = () => {
        if (entry.disposed) return;
        const dpr = currentDpr();
        if (dpr !== entry.lastDpr) {
          handleTransition();
        }
      };
      entry.onResize = onResize;
      armDpr();
      if (typeof window.addEventListener === 'function') {
        window.addEventListener('resize', onResize);
      }
      watchers.set(id, entry);
    }

    export function nve_web_canvas_unwatch_dpr(id) {
      const entry = watchers.get(id);
      if (!entry) return;
      entry.disposed = true;
      watchers.delete(id);
      if (entry.dprMql && entry.onDprMqlChange) {
        try { entry.dprMql.removeEventListener('change', entry.onDprMqlChange); } catch (_) {}
        entry.dprMql = null;
      }
      if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function' && entry.onResize) {
        try { window.removeEventListener('resize', entry.onResize); } catch (_) {}
      }
    }

    export function nve_web_canvas_watcher_count() {
      return watchers.size;
    }

    export function nve_web_canvas_dpr_mql_fires() {
      return dprMqlFires;
    }

    export function nve_web_canvas_schedule_reap(cb) {
      const run = () => { try { cb(); } catch (_) {} };
      if (typeof queueMicrotask === 'function') {
        queueMicrotask(run);
      } else {
        Promise.resolve().then(run);
      }
    }
    ")]
    extern "C" {
        fn nve_web_canvas_watch_dpr(id: f64, on_change: &JsValue);
        fn nve_web_canvas_unwatch_dpr(id: f64);
        fn nve_web_canvas_watcher_count() -> u32;
        fn nve_web_canvas_dpr_mql_fires() -> u32;
        fn nve_web_canvas_schedule_reap(cb: &JsValue);
    }

    struct MountedCanvasEntry {
        canvas: web_sys::HtmlCanvasElement,
        geometry: MountedCanvasGeometry,
        draw_list: Option<DrawList>,
    }

    type WasmWatcherCore =
        DprWatcherCore<Option<DirectCanvasRegistry>, MountedCanvasEntry, Closure<dyn FnMut()>>;

    thread_local! {
        static CORE: RefCell<WasmWatcherCore> = RefCell::new(DprWatcherCore::new());
        static REAP_SCHEDULED: Cell<bool> = const { Cell::new(false) };
        static REAP_CLOSURE: Closure<dyn FnMut()> = Closure::new(|| {
            REAP_SCHEDULED.with(|f| f.set(false));
            reap_deferred_closures();
        });
    }

    fn reap_deferred_closures() {
        let evicted = CORE.with(|core| core.borrow_mut().reap_deferred());
        drop(evicted);
    }

    fn schedule_deferred_reap() {
        if !REAP_SCHEDULED.with(|f| f.replace(true)) {
            REAP_CLOSURE.with(|reap| nve_web_canvas_schedule_reap(reap.as_ref()));
        }
    }

    struct ActiveGuard(u64);

    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            let needs_reap = CORE.with(|core| core.borrow_mut().leave(self.0));
            if needs_reap {
                schedule_deferred_reap();
            }
        }
    }

    pub(crate) fn track_canvas(
        system_id: u64,
        direct: Option<&DirectCanvasRegistry>,
        node: NodeId,
        canvas: web_sys::HtmlCanvasElement,
        geometry: MountedCanvasGeometry,
        draw_list: Option<DrawList>,
    ) {
        reap_deferred_closures();
        let entry = MountedCanvasEntry {
            canvas,
            geometry,
            draw_list,
        };
        let needs_arm = CORE.with(|core| {
            core.borrow_mut().upsert(
                system_id,
                || direct.cloned(),
                |slot| {
                    if slot.is_none() && direct.is_some() {
                        *slot = direct.cloned();
                    }
                },
                node,
                entry,
            ) == WatcherTransition::Arm
        });
        if needs_arm {
            let cb = Closure::<dyn FnMut()>::new(move || repaint_on_dpr_change(system_id));
            nve_web_canvas_watch_dpr(system_id as f64, cb.as_ref());
            let (should_unwatch, evicted) =
                CORE.with(|core| core.borrow_mut().commit_armed_closure(system_id, cb));
            if should_unwatch {
                nve_web_canvas_unwatch_dpr(system_id as f64);
            }
            drop(evicted);
        }
    }

    pub(crate) fn untrack_canvas(system_id: u64, node: NodeId) {
        let (disarmed, evicted) = CORE.with(|core| core.borrow_mut().untrack(system_id, node));
        if disarmed {
            nve_web_canvas_unwatch_dpr(system_id as f64);
        }
        drop(evicted);
    }

    pub(crate) fn clear_system(system_id: u64) {
        let (disarmed, evicted) = CORE.with(|core| core.borrow_mut().clear_system(system_id));
        if disarmed {
            nve_web_canvas_unwatch_dpr(system_id as f64);
        }
        drop(evicted);
    }

    pub(crate) fn dispose_system(system_id: u64) {
        let evicted = CORE.with(|core| core.borrow_mut().dispose_system(system_id));
        nve_web_canvas_unwatch_dpr(system_id as f64);
        drop(evicted);
    }

    fn repaint_on_dpr_change(system_id: u64) {
        CORE.with(|core| core.borrow_mut().enter(system_id));
        let _guard = ActiveGuard(system_id);

        let retained = CORE.with(|core| {
            core.borrow_mut().retain_and_snapshot(
                system_id,
                |_, entry| entry.canvas.is_connected(),
                Clone::clone,
                |&node, e| (node, e.canvas.clone(), e.geometry, e.draw_list.clone()),
            )
        });
        if retained.disarmed {
            nve_web_canvas_unwatch_dpr(system_id as f64);
        }
        drop(retained.evicted);
        let Some((direct, items)) = retained.snapshot else {
            return;
        };
        // Paint strictly outside `CORE` borrows so re-entrant callbacks cannot borrow-panic
        // or drop the active `Closure` generation while it is executing on the call stack.
        for (node, canvas, geometry, draw_list) in items {
            if !canvas.is_connected() {
                continue;
            }
            paint_canvas_element(
                &canvas,
                geometry,
                node,
                direct.as_ref(),
                draw_list.as_ref(),
            );
        }
    }

    pub(crate) fn debug_counts() -> CanvasDprWatcherCounts {
        let (tracked_canvases, armed_systems) = CORE.with(|core| core.borrow().counts());
        CanvasDprWatcherCounts {
            tracked_canvases,
            armed_systems,
            js_watchers: nve_web_canvas_watcher_count() as usize,
        }
    }

    pub(crate) fn debug_dpr_mql_fire_count() -> u32 {
        nve_web_canvas_dpr_mql_fires()
    }
}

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
