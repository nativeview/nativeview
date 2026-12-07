//! `wasm32` DOM `devicePixelRatio` + `rAF`-coalesced `ResizeObserver` watcher for mounted
//! `<canvas>` elements, backed by [`super::DprWatcherCore`] (`ReentrantSlotSlab`).

use std::cell::{Cell, RefCell};

use nativeview_canvas::{DirectCanvasRegistry, DrawList};
use nativeview_store::NodeId;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;

use super::{
    needs_resize_repaint, CanvasDprWatcherCounts, DprWatcherCore, WatcherTransition,
};
use crate::painter::{
    compute_canvas_backing_size, current_clamped_dpr, measure_canvas_css_box,
    paint_canvas_element_with_size, resolve_canvas_logical_size, should_skip_hidden_resize_repaint,
    MountedCanvasGeometry,
};

#[wasm_bindgen(inline_js = "
const watchers = new Map();
let dprMqlFires = 0;

function currentDpr() {
  if (typeof window === 'undefined') return 1.0;
  const d = Number(window.devicePixelRatio);
  return Number.isFinite(d) && d > 0 ? d : 1.0;
}

export function nv_web_canvas_watch_dpr(id, onChange) {
  if (typeof window === 'undefined') return;
  nv_web_canvas_unwatch_dpr(id);
  const entry = {
    disposed: false,
    dprMql: null,
    lastDpr: currentDpr(),
    onDprMqlChange: null,
    onResize: null,
    resizeObserver: null,
    observed: new Map(),
    rafId: 0,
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
    try { onChange(true); } catch (_) {}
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
  const scheduleResizeRepaint = () => {
    if (entry.disposed || entry.rafId !== 0) return;
    const run = () => {
      entry.rafId = 0;
      if (entry.disposed) return;
      try { onChange(false); } catch (_) {}
    };
    if (typeof window.requestAnimationFrame === 'function') {
      entry.rafId = window.requestAnimationFrame(run);
    } else {
      entry.rafId = 1;
      queueMicrotask(run);
    }
  };
  if (typeof ResizeObserver === 'function') {
    try {
      entry.resizeObserver = new ResizeObserver((entries) => {
        if (entry.disposed) return;
        let dirty = false;
        for (let i = 0; i < entries.length; i++) {
          const item = entries[i];
          const target = item.target;
          if (!target || !target.isConnected) continue;
          const cw = Number(target.clientWidth);
          const ch = Number(target.clientHeight);
          const box = item.contentBoxSize && item.contentBoxSize[0];
          const w = cw > 0 ? cw : (box ? box.inlineSize : item.contentRect.width);
          const h = ch > 0 ? ch : (box ? box.blockSize : item.contentRect.height);
          if (!(w > 0 && h > 0)) continue;
          const prev = entry.observed.get(target);
          if (!prev || Math.abs(prev[0] - w) > 0.25 || Math.abs(prev[1] - h) > 0.25) {
            entry.observed.set(target, [w, h]);
            dirty = true;
          }
        }
        if (dirty) scheduleResizeRepaint();
      });
    } catch (_) {}
  }
  armDpr();
  if (typeof window.addEventListener === 'function') {
    window.addEventListener('resize', onResize);
  }
  watchers.set(id, entry);
}

export function nv_web_canvas_observe_element(id, el, w, h) {
  const entry = watchers.get(id);
  if (!entry || entry.disposed || !entry.resizeObserver || !el) return;
  const already = entry.observed.has(el);
  entry.observed.set(el, [w, h]);
  if (!already) {
    try { entry.resizeObserver.observe(el); } catch (_) {}
  }
}

export function nv_web_canvas_unobserve_element(id, el) {
  const entry = watchers.get(id);
  if (!entry || !el || !entry.observed.has(el)) return;
  entry.observed.delete(el);
  if (entry.resizeObserver) {
    try { entry.resizeObserver.unobserve(el); } catch (_) {}
  }
}

export function nv_web_canvas_unwatch_dpr(id) {
  const entry = watchers.get(id);
  if (!entry) return;
  entry.disposed = true;
  watchers.delete(id);
  if (entry.rafId !== 0) {
    if (typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
      try { window.cancelAnimationFrame(entry.rafId); } catch (_) {}
    }
    entry.rafId = 0;
  }
  if (entry.resizeObserver) {
    try { entry.resizeObserver.disconnect(); } catch (_) {}
    entry.resizeObserver = null;
  }
  entry.observed.clear();
  if (entry.dprMql && entry.onDprMqlChange) {
    try { entry.dprMql.removeEventListener('change', entry.onDprMqlChange); } catch (_) {}
    entry.dprMql = null;
  }
  if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function' && entry.onResize) {
    try { window.removeEventListener('resize', entry.onResize); } catch (_) {}
  }
}

export function nv_web_canvas_watcher_count() {
  return watchers.size;
}

export function nv_web_canvas_dpr_mql_fires() {
  return dprMqlFires;
}

export function nv_web_canvas_schedule_reap(cb) {
  const run = () => { try { cb(); } catch (_) {} };
  if (typeof queueMicrotask === 'function') {
    queueMicrotask(run);
  } else {
    Promise.resolve().then(run);
  }
}
")]
extern "C" {
    fn nv_web_canvas_watch_dpr(id: f64, on_change: &JsValue);
    fn nv_web_canvas_observe_element(id: f64, el: &web_sys::Element, w: f64, h: f64);
    fn nv_web_canvas_unobserve_element(id: f64, el: &web_sys::Element);
    fn nv_web_canvas_unwatch_dpr(id: f64);
    fn nv_web_canvas_watcher_count() -> u32;
    fn nv_web_canvas_dpr_mql_fires() -> u32;
    fn nv_web_canvas_schedule_reap(cb: &JsValue);
}

struct MountedCanvasEntry {
    canvas: web_sys::HtmlCanvasElement,
    geometry: MountedCanvasGeometry,
    draw_list: Option<DrawList>,
    last_paint: Option<(f64, f64, f64)>,
}

type WasmWatcherCore =
    DprWatcherCore<Option<DirectCanvasRegistry>, MountedCanvasEntry, Closure<dyn FnMut(bool)>>;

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
        REAP_CLOSURE.with(|reap| nv_web_canvas_schedule_reap(reap.as_ref()));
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn track_canvas(
    system_id: u64,
    direct: Option<&DirectCanvasRegistry>,
    node: NodeId,
    canvas: web_sys::HtmlCanvasElement,
    geometry: MountedCanvasGeometry,
    draw_list: Option<DrawList>,
    last_paint: Option<(f64, f64, f64)>,
) {
    reap_deferred_closures();
    let entry = MountedCanvasEntry {
        canvas: canvas.clone(),
        geometry,
        draw_list,
        last_paint,
    };
    let (transition, replaced) = CORE.with(|core| {
        core.borrow_mut().upsert_entry(
            system_id,
            |slot| {
                if slot.is_none() && direct.is_some() {
                    *slot = direct.cloned();
                }
            },
            node,
            entry,
        )
    });
    if let Some(prev) = replaced
        && prev.canvas != canvas
    {
        nv_web_canvas_unobserve_element(system_id as f64, prev.canvas.as_ref());
    }
    if transition == WatcherTransition::Arm {
        let cb = Closure::<dyn FnMut(bool)>::new(move |force_all| {
            repaint_on_change(system_id, force_all);
        });
        nv_web_canvas_watch_dpr(system_id as f64, cb.as_ref());
        let (should_unwatch, evicted) =
            CORE.with(|core| core.borrow_mut().commit_armed_closure(system_id, cb));
        if should_unwatch {
            nv_web_canvas_unwatch_dpr(system_id as f64);
        }
        drop(evicted);
    }
    let (obs_w, obs_h) = last_paint.map_or((0.0, 0.0), |(w, h, _)| (w, h));
    nv_web_canvas_observe_element(system_id as f64, canvas.as_ref(), obs_w, obs_h);
}

pub(crate) fn untrack_canvas(system_id: u64, node: NodeId) {
    crate::CANVAS_LOCKS.with(|l| l.forget(system_id, node));
    let (disarmed, evicted, removed) = CORE.with(|core| core.borrow_mut().untrack_entry(system_id, node));
    if disarmed {
        nv_web_canvas_unwatch_dpr(system_id as f64);
    } else if let Some(entry) = removed {
        nv_web_canvas_unobserve_element(system_id as f64, entry.canvas.as_ref());
    }
    drop(evicted);
}

pub(crate) fn clear_system(system_id: u64) {
    crate::CANVAS_LOCKS.with(|l| l.forget_system(system_id));
    let (disarmed, evicted) = CORE.with(|core| core.borrow_mut().clear_system(system_id));
    if disarmed {
        nv_web_canvas_unwatch_dpr(system_id as f64);
    }
    drop(evicted);
}

pub(crate) fn dispose_system(system_id: u64) {
    let evicted = CORE.with(|core| core.borrow_mut().dispose_system(system_id));
    nv_web_canvas_unwatch_dpr(system_id as f64);
    drop(evicted);
}

fn repaint_on_change(system_id: u64, force_all: bool) {
    CORE.with(|core| core.borrow_mut().enter(system_id));
    let _guard = ActiveGuard(system_id);

    let retained = CORE.with(|core| {
        core.borrow_mut().retain_and_snapshot(
            system_id,
            |_, entry| entry.canvas.is_connected(),
            |&node, e| (node, e.canvas.clone(), e.geometry, e.draw_list.clone(), e.last_paint),
        )
    });
    if retained.disarmed {
        nv_web_canvas_unwatch_dpr(system_id as f64);
    } else {
        for pruned in retained.pruned {
            nv_web_canvas_unobserve_element(system_id as f64, pruned.canvas.as_ref());
        }
    }
    drop(retained.evicted);
    let Some((direct, items)) = retained.snapshot else {
        return;
    };
    let dpr = current_clamped_dpr();
    // Paint strictly outside `CORE` borrows so re-entrant callbacks cannot borrow-panic
    // or drop the active `Closure` generation while it is executing on the call stack.
    for (node, canvas, geometry, draw_list, last_paint) in items {
        if !canvas.is_connected() {
            continue;
        }
        let (css_w, css_h) = measure_canvas_css_box(&canvas);
        if should_skip_hidden_resize_repaint(force_all, css_w, css_h) {
            continue;
        }
        let (logical_w, logical_h) = resolve_canvas_logical_size(
            css_w,
            css_h,
            geometry.explicit_w,
            geometry.explicit_h,
        );
        let (bw, bh) = compute_canvas_backing_size(logical_w, logical_h, dpr);
        let needs_paint = force_all
            || canvas.width() != bw
            || canvas.height() != bh
            || needs_resize_repaint(last_paint, (logical_w, logical_h, dpr));
        if !needs_paint {
            continue;
        }
        CORE.with(|core| {
            if let Some(entry) = core.borrow_mut().get_entry_mut(system_id, node)
                && entry.canvas == canvas
            {
                entry.last_paint = Some((logical_w, logical_h, dpr));
            }
        });
        nv_web_canvas_observe_element(system_id as f64, canvas.as_ref(), logical_w, logical_h);
        paint_canvas_element_with_size(
            system_id,
            &canvas,
            logical_w,
            logical_h,
            dpr,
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
        js_watchers: nv_web_canvas_watcher_count() as usize,
    }
}

pub(crate) fn debug_dpr_mql_fire_count() -> u32 {
    nv_web_canvas_dpr_mql_fires()
}
