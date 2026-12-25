//! `wasm32` lazy `ResizeObserver`, `devicePixelRatio` (`matchMedia`), and shared
//! `requestAnimationFrame` driver for mounted shader `<canvas>` elements.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = "
const watchers = new Map();
let rafId = 0;
let rafCb = null;

function currentDpr() {
  if (typeof window === 'undefined') return 1.0;
  const d = Number(window.devicePixelRatio);
  return Number.isFinite(d) && d > 0 ? d : 1.0;
}

export function nv_web_shader_watch_dpr(id, onChange) {
  if (typeof window === 'undefined') return;
  nv_web_shader_unwatch_dpr(id);
  const entry = {
    disposed: false,
    dprMql: null,
    motionMql: null,
    onMotionChange: null,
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
  if (typeof window.matchMedia === 'function') {
    try {
      entry.motionMql = window.matchMedia('(prefers-reduced-motion: reduce)');
      entry.motionMql.addEventListener('change', handleTransition);
      entry.onMotionChange = handleTransition;
    } catch (_) {}
  }
  if (typeof window.addEventListener === 'function') {
    window.addEventListener('resize', onResize);
  }
  watchers.set(id, entry);
}

export function nv_web_shader_observe_element(id, el, w, h) {
  const entry = watchers.get(id);
  if (!entry || entry.disposed || !entry.resizeObserver || !el) return;
  const already = entry.observed.has(el);
  entry.observed.set(el, [w, h]);
  if (!already) {
    try { entry.resizeObserver.observe(el); } catch (_) {}
  }
}

export function nv_web_shader_unobserve_element(id, el) {
  const entry = watchers.get(id);
  if (!entry || !el || !entry.observed.has(el)) return;
  entry.observed.delete(el);
  if (entry.resizeObserver) {
    try { entry.resizeObserver.unobserve(el); } catch (_) {}
  }
}

export function nv_web_shader_unwatch_dpr(id) {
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
  if (entry.motionMql && entry.onMotionChange) {
    try { entry.motionMql.removeEventListener('change', entry.onMotionChange); } catch (_) {}
    entry.motionMql = null;
  }
  if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function' && entry.onResize) {
    try { window.removeEventListener('resize', entry.onResize); } catch (_) {}
  }
}

export function nv_web_shader_arm_raf(onFrame) {
  if (typeof window === 'undefined' || typeof window.requestAnimationFrame !== 'function') return;
  rafCb = onFrame;
  if (rafId !== 0) return;
  const step = (ts) => {
    rafId = 0;
    const cb = rafCb;
    if (!cb) return;
    let keepRunning = false;
    try { keepRunning = !!cb(ts); } catch (_) { keepRunning = false; }
    if (keepRunning && rafCb === cb && rafId === 0) {
      rafId = window.requestAnimationFrame(step);
    }
  };
  rafId = window.requestAnimationFrame(step);
}

export function nv_web_shader_disarm_raf() {
  rafCb = null;
  if (rafId !== 0) {
    if (typeof window !== 'undefined' && typeof window.cancelAnimationFrame === 'function') {
      try { window.cancelAnimationFrame(rafId); } catch (_) {}
    }
    rafId = 0;
  }
}

export function nv_web_shader_schedule_microtask(cb) {
  const run = () => { try { cb(); } catch (_) {} };
  if (typeof queueMicrotask === 'function') {
    queueMicrotask(run);
  } else {
    Promise.resolve().then(run);
  }
}
")]
extern "C" {
    pub(crate) fn nv_web_shader_watch_dpr(id: f64, on_change: &JsValue);
    pub(crate) fn nv_web_shader_observe_element(
        id: f64,
        el: &web_sys::Element,
        w: f64,
        h: f64,
    );
    pub(crate) fn nv_web_shader_unobserve_element(id: f64, el: &web_sys::Element);
    pub(crate) fn nv_web_shader_unwatch_dpr(id: f64);
    pub(crate) fn nv_web_shader_arm_raf(on_frame: &JsValue);
    pub(crate) fn nv_web_shader_disarm_raf();
    pub(crate) fn nv_web_shader_schedule_microtask(cb: &JsValue);
}

#[inline]
pub(crate) fn performance_now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now())
        .filter(|t| t.is_finite())
        .unwrap_or(0.0)
}
