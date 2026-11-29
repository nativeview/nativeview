//! Lazy, re-entrancy-safe `devicePixelRatio` watcher for mounted Web `<canvas>` elements.
//!
//! Arms a single re-arming `matchMedia("(resolution: <dpr>dppx)")` + `resize` DPR-transition
//! listener per [`CanvasWebSystem`] instance strictly while at least one `<canvas>` is mounted
//! (zero idle listeners on pages with zero canvases), repaints all connected canvases on DPR
//! change without holding any `RefCell` borrow across user paint callbacks, and cleans up
//! deterministically on last-node removal, `reset()`, `dispose()`, or `Drop`.

#[cfg(any(target_arch = "wasm32", test))]
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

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
    active_depth: usize,
}

#[cfg(any(target_arch = "wasm32", test))]
impl<T> Default for DprTrackingState<T> {
    fn default() -> Self {
        Self {
            nodes: HashMap::new(),
            armed: false,
            active_depth: 0,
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
    pub(crate) fn is_active(&self) -> bool {
        self.active_depth > 0
    }

    #[inline]
    pub(crate) fn enter(&mut self) {
        self.active_depth += 1;
    }

    #[inline]
    pub(crate) fn leave(&mut self) {
        self.active_depth = self.active_depth.saturating_sub(1);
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
    use std::collections::HashMap;

    use nve_canvas::{DirectCanvasRegistry, DrawList};
    use nve_store::NodeId;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::prelude::*;

    use super::{CanvasDprWatcherCounts, DprTrackingState, WatcherTransition};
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

    struct MountedCanvasSystem {
        direct: Option<DirectCanvasRegistry>,
        state: DprTrackingState<MountedCanvasEntry>,
        on_dpr_change: Option<Closure<dyn FnMut()>>,
    }

    impl MountedCanvasSystem {
        fn new(direct: Option<DirectCanvasRegistry>) -> Self {
            Self {
                direct,
                state: DprTrackingState::default(),
                on_dpr_change: None,
            }
        }
    }

    thread_local! {
        static SYSTEMS: RefCell<HashMap<u64, MountedCanvasSystem>> = RefCell::new(HashMap::new());
        static DEFERRED_CLOSURES: RefCell<Vec<Closure<dyn FnMut()>>> = const { RefCell::new(Vec::new()) };
        static REAP_SCHEDULED: Cell<bool> = const { Cell::new(false) };
        static REAP_CLOSURE: Closure<dyn FnMut()> = Closure::new(|| {
            REAP_SCHEDULED.with(|f| f.set(false));
            reap_deferred_closures();
        });
    }

    fn reap_deferred_closures() {
        let evicted = DEFERRED_CLOSURES.with(|d| core::mem::take(&mut *d.borrow_mut()));
        drop(evicted);
    }

    fn defer_closure(cb: Closure<dyn FnMut()>) {
        DEFERRED_CLOSURES.with(|d| d.borrow_mut().push(cb));
        if !REAP_SCHEDULED.with(|f| f.replace(true)) {
            REAP_CLOSURE.with(|reap| nve_web_canvas_schedule_reap(reap.as_ref()));
        }
    }

    fn disarm_system_closure(id: u64, sys: &mut MountedCanvasSystem) {
        nve_web_canvas_unwatch_dpr(id as f64);
        if let Some(cb) = sys.on_dpr_change.take() {
            if sys.state.is_active() {
                defer_closure(cb);
            } else {
                drop(cb);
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
        let needs_arm = SYSTEMS.with(|systems| {
            let mut map = systems.borrow_mut();
            let sys = map
                .entry(system_id)
                .or_insert_with(|| MountedCanvasSystem::new(direct.cloned()));
            if sys.direct.is_none() && direct.is_some() {
                sys.direct = direct.cloned();
            }
            sys.state.upsert(node, entry) == WatcherTransition::Arm
        });
        if needs_arm {
            let cb = Closure::<dyn FnMut()>::new(move || repaint_on_dpr_change(system_id));
            nve_web_canvas_watch_dpr(system_id as f64, cb.as_ref());
            let mut stale_cb = None;
            SYSTEMS.with(|systems| {
                let mut map = systems.borrow_mut();
                if let Some(sys) = map.get_mut(&system_id)
                    && sys.state.is_armed()
                {
                    stale_cb = sys.on_dpr_change.replace(cb);
                } else {
                    nve_web_canvas_unwatch_dpr(system_id as f64);
                    stale_cb = Some(cb);
                }
            });
            drop(stale_cb);
        }
    }

    pub(crate) fn untrack_canvas(system_id: u64, node: NodeId) {
        let mut drop_cb = None;
        SYSTEMS.with(|systems| {
            let mut map = systems.borrow_mut();
            let Some(sys) = map.get_mut(&system_id) else {
                return;
            };
            if sys.state.remove(node) == WatcherTransition::Disarm {
                nve_web_canvas_unwatch_dpr(system_id as f64);
                if let Some(cb) = sys.on_dpr_change.take() {
                    if sys.state.is_active() {
                        defer_closure(cb);
                    } else {
                        drop_cb = Some(cb);
                    }
                }
            }
        });
        drop(drop_cb);
    }

    pub(crate) fn clear_system(system_id: u64) {
        let mut drop_cb = None;
        SYSTEMS.with(|systems| {
            let mut map = systems.borrow_mut();
            let Some(sys) = map.get_mut(&system_id) else {
                return;
            };
            if sys.state.clear() == WatcherTransition::Disarm {
                nve_web_canvas_unwatch_dpr(system_id as f64);
                if let Some(cb) = sys.on_dpr_change.take() {
                    if sys.state.is_active() {
                        defer_closure(cb);
                    } else {
                        drop_cb = Some(cb);
                    }
                }
            }
        });
        drop(drop_cb);
    }

    pub(crate) fn dispose_system(system_id: u64) {
        nve_web_canvas_unwatch_dpr(system_id as f64);
        let removed = SYSTEMS.with(|systems| systems.borrow_mut().remove(&system_id));
        if let Some(mut sys) = removed {
            disarm_system_closure(system_id, &mut sys);
        }
    }

    fn repaint_on_dpr_change(system_id: u64) {
        struct ActiveGuard(u64);
        impl Drop for ActiveGuard {
            fn drop(&mut self) {
                SYSTEMS.with(|systems| {
                    if let Some(sys) = systems.borrow_mut().get_mut(&self.0) {
                        sys.state.leave();
                    }
                });
            }
        }

        let snapshot = SYSTEMS.with(|systems| {
            let mut map = systems.borrow_mut();
            let sys = map.get_mut(&system_id)?;
            sys.state.enter();
            let transition = sys.state.retain(|_, entry| entry.canvas.is_connected());
            if transition == WatcherTransition::Disarm {
                disarm_system_closure(system_id, sys);
                return Some((sys.direct.clone(), Vec::new()));
            }
            let items: Vec<(NodeId, web_sys::HtmlCanvasElement, MountedCanvasGeometry, Option<DrawList>)> = sys
                .state
                .iter()
                .map(|(&node, e)| (node, e.canvas.clone(), e.geometry, e.draw_list.clone()))
                .collect();
            Some((sys.direct.clone(), items))
        });
        let Some((direct, items)) = snapshot else {
            return;
        };
        let _guard = ActiveGuard(system_id);
        // Paint strictly outside `SYSTEMS` borrow so re-entrant callbacks cannot borrow-panic.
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
        SYSTEMS.with(|systems| {
            let map = systems.borrow();
            let mut tracked_canvases = 0usize;
            let mut armed_systems = 0usize;
            for sys in map.values() {
                tracked_canvases += sys.state.len();
                if sys.state.is_armed() {
                    armed_systems += 1;
                }
            }
            CanvasDprWatcherCounts {
                tracked_canvases,
                armed_systems,
                js_watchers: nve_web_canvas_watcher_count() as usize,
            }
        })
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
