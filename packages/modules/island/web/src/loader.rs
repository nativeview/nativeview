//! Browser island controller: the one place that watches [`nativeview_island::IslandTrigger`]s.
//!
//! Both island kinds share the trigger watcher and the [`nativeview_island::attr`] vocabulary
//! (stamped on live-created elements too, SSR writes it up front). When an island's trigger
//! fires, its element gets [`attr::HYDRATED`] and dispatches [`attr::HYDRATED_EVENT`]; then:
//!
//! - an [`nativeview_island::Island`] loads its module. Islands of every module on the page share
//!   one record, `document.__nvHost.islands[instance]`; each entry tracks its `id`, module URL,
//!   the controller returned by `mount_island(app, mountId, config)` and its lifecycle state
//!   (`pending -> loading -> mounted <-> paused/resumed -> destroyed`, `failed` on a load or
//!   control error), mirrored on the mount root as [`attr::STATE`]. Wasm-bindgen module inits are
//!   memoized per URL, so two islands of the same bundle share one wasm instance.
//! - an [`nativeview_island::IslandRegion`] is done: its subtree belongs to the host app.

use std::sync::Once;

use nativeview_island::{attr, IslandTrigger};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
const A = {};
export function nv_island_vocabulary(island, hydrate, hydrated, state, event, src) {
  Object.assign(A, { island, hydrate, hydrated, state, event, src });
}
const host = () => (document.__nvHost ??= {});
const islands = () => (host().islands ??= {});
const regions = new Map();
const isCurrent = (s) => islands()[s.id] === s;
const mark = (s, state) => {
  s.state = state;
  if (isCurrent(s)) s.root.setAttribute(A.state, state);
};
function stamp(el, id, triggerName) {
  if (el.getAttribute(A.island) !== id) el.setAttribute(A.island, id);
  if (el.getAttribute(A.hydrate) !== triggerName) el.setAttribute(A.hydrate, triggerName);
}
function activate(el, id, triggerName) {
  el.setAttribute(A.hydrated, 'true');
  el.dispatchEvent(new CustomEvent(A.event, { bubbles: true, detail: { islandId: id, trigger: triggerName } }));
}
// Runs `go` once `trigger` (`IslandTrigger` discriminant) fires for `el`, never synchronously
// (a `load` island activates in a microtask, outside the host's commit); returns its cancel
// function.
function watch(el, trigger, go) {
  if (trigger === 4) {
    const tier = String(document.__nvHost?.deviceTier || document.documentElement?.dataset?.nvTier || '').trim().toLowerCase();
    trigger = tier === 'constrained' ? 3 : 0;
  }
  if (trigger === 1 && 'IntersectionObserver' in window) {
    const io = new IntersectionObserver((es) => {
      if (es.some((e) => e.isIntersecting)) { io.disconnect(); go(); }
    }, { rootMargin: '200px' });
    io.observe(el);
    return () => io.disconnect();
  }
  if (trigger === 2) {
    const ric = window.requestIdleCallback;
    const t = ric ? ric(go, { timeout: 2000 }) : setTimeout(go, 200);
    return () => (ric ? cancelIdleCallback(t) : clearTimeout(t));
  }
  if (trigger === 3) {
    const evs = ['pointerdown', 'focusin', 'keydown'];
    const off = () => { for (const e of evs) el.removeEventListener(e, f, true); };
    const f = () => { off(); go(); };
    for (const e of evs) el.addEventListener(e, f, true);
    return off;
  }
  let live = true;
  queueMicrotask(() => { if (live) go(); });
  return () => { live = false; };
}
function drainReplay(id) {
  const replay = host().replay;
  if (!replay) return;
  if (typeof replay[id] === 'function') {
    try { replay[id](); } catch (_) {}
  }
  delete replay[id];
}
function schedule(s) {
  if (s.suspended) {
    mark(s, 'paused');
    return;
  }
  s.cancel = watch(s.el, s.trigger, () => {
    s.cancel = null;
    activate(s.el, s.id, s.triggerName);
    load(s);
  });
}
function effectiveConfig(s) {
  if (!s.pendingReset) return s.config;
  s.pendingReset = false;
  return s.config ? s.config + '&reset=1' : 'reset=1';
}
async function load(s) {
  if (!isCurrent(s)) return;
  mark(s, 'loading');
  try {
    const m = await import(s.src);
    const mods = (host().modules ??= {});
    if (!mods[s.src]) {
      mods[s.src] = Promise.resolve(m.default()).catch((err) => {
        delete mods[s.src];
        throw err;
      });
    }
    await mods[s.src];
    if (!isCurrent(s)) {
      s.state = 'destroyed';
      return;
    }
    const cfg = effectiveConfig(s);
    s.ctrl = m.mount_island(s.app, s.id, cfg);
    mark(s, 'mounted');
    if (s.pendingReset) {
      s.pendingReset = false;
      s.ctrl.reset();
    }
    if (s.suspended) {
      s.ctrl.suspend();
      mark(s, 'paused');
    }
  } catch (e) {
    if (isCurrent(s)) mark(s, 'failed');
    console.error('[nv] island ' + s.id + ' failed to load', e);
  }
}
function drop(s) {
  s.cancel?.();
  s.cancel = null;
  const ctrl = s.ctrl;
  s.ctrl = null;
  if (ctrl) {
    try { ctrl.unmount(); } catch (e) { console.error(e); }
    try { ctrl.free?.(); } catch (_) {}
  }
  drainReplay(s.id);
  s.root.textContent = '';
  s.root.removeAttribute('data-nv-live');
  s.el.removeAttribute(A.hydrated);
  if (isCurrent(s)) s.root.setAttribute(A.state, 'destroyed');
  s.state = 'destroyed';
}
export function nv_island_sync(owner, el, app, src, id, config, trigger, triggerName, generation, suspended) {
  stamp(el, id, triggerName);
  let root = el.querySelector(':scope > [data-nv-root]');
  if (!root) {
    root = document.createElement('div');
    root.setAttribute('data-nv-root', '');
    el.appendChild(root);
  }
  const all = islands();
  if (root.id && root.id !== id && all[root.id]) {
    const oldId = root.id;
    drop(all[oldId]);
    delete all[oldId];
  }
  root.id = id;
  root.setAttribute('data-nv-scope', id);
  root.dataset.nvApp = app;
  let s = all[id];
  if (s) {
    const canAdopt = s.owner === 0 && s.state !== 'destroyed' && s.state !== 'failed';
    if ((s.owner === owner || canAdopt) && s.app === app && s.src === src && s.config === config && s.root === root) {
      if (canAdopt) {
        s.owner = owner;
        s.el = el;
        s.generation = generation;
      }
    } else {
      drop(s);
      delete all[id];
      s = null;
    }
  }
  if (!s) {
    s = all[id] = {
      owner, el, id, app, src, config, trigger, triggerName, generation, suspended,
      pendingReset: false, root, ctrl: null, cancel: null, state: '',
    };
    mark(s, 'pending');
    schedule(s);
    return;
  }
  if (s.trigger !== trigger) {
    s.trigger = trigger;
    s.triggerName = triggerName;
    if (s.state === 'pending') {
      s.cancel?.();
      s.cancel = null;
      schedule(s);
    }
  }
  if (s.generation !== generation) {
    s.generation = generation;
    if (s.ctrl) {
      try {
        s.ctrl.reset();
        mark(s, s.suspended ? 'paused' : 'mounted');
      } catch (e) {
        mark(s, 'failed');
        console.error('[nv] island ' + s.id + ' reset failed', e);
      }
    } else {
      s.pendingReset = true;
    }
  }
  if (s.suspended !== suspended) {
    s.suspended = suspended;
    if (s.ctrl) {
      try {
        suspended ? s.ctrl.suspend() : s.ctrl.resume();
        mark(s, suspended ? 'paused' : 'resumed');
      } catch (e) {
        mark(s, 'failed');
        console.error('[nv] island ' + s.id + ' suspend/resume failed', e);
      }
    } else if (suspended) {
      s.cancel?.();
      s.cancel = null;
      if (s.state === 'pending') mark(s, 'paused');
    } else if (s.state === 'paused') {
      mark(s, 'pending');
      schedule(s);
    }
  }
}
export function nv_island_unmount_el(el) {
  const root = el && el.querySelector(':scope > [data-nv-root]');
  const id = root && root.id;
  if (!id) return;
  const all = islands();
  const s = all[id];
  if (!s) {
    drainReplay(id);
    return;
  }
  drop(s);
  delete all[id];
}
export function nv_island_reset_owner(owner) {
  const all = islands();
  for (const id of Object.keys(all)) {
    if (all[id]?.owner === owner) {
      drop(all[id]);
      delete all[id];
    }
  }
  for (const [el, r] of regions) {
    if (r.owner === owner) {
      r.cancel?.();
      regions.delete(el);
    }
  }
}
function isModuleIsland(el, s) {
  return !!(
    s.src ||
    el.hasAttribute(A.src) ||
    el.hasAttribute('data-nv-chunk') ||
    el.hasAttribute('data-nv-js-src') ||
    el.querySelector(':scope > [data-nv-root]')
  );
}
function claimStandaloneRegion(el, id) {
  const all = islands();
  const s = all[id];
  if (s && s.owner === 0 && s.el === el && !s.ctrl && !isModuleIsland(el, s)) {
    s.cancel?.();
    s.cancel = null;
    delete all[id];
    el.removeAttribute(A.state);
    return { hydrated: s.state === 'mounted' || el.getAttribute(A.hydrated) === 'true' };
  }
  return null;
}
export function nv_region_sync(owner, el, id, trigger, triggerName) {
  const prevId = el.getAttribute(A.island);
  if (prevId && prevId !== id) claimStandaloneRegion(el, prevId);
  stamp(el, id, triggerName);
  const adopted = claimStandaloneRegion(el, id);
  const prev = regions.get(el);
  if (prev && prev.id === id && (prev.done || prev.trigger === trigger)) return;
  prev?.cancel?.();
  if (adopted?.hydrated) {
    regions.set(el, { owner, id, trigger, done: true, cancel: null });
    return;
  }
  el.removeAttribute(A.hydrated);
  const r = { owner, id, trigger, done: false, cancel: null };
  regions.set(el, r);
  r.cancel = watch(el, trigger, () => {
    r.cancel = null;
    if (!el.isConnected) {
      regions.delete(el);
      return;
    }
    r.done = true;
    activate(el, id, triggerName);
  });
}
export function nv_region_remove(el) {
  const r = regions.get(el);
  const id = r?.id || el.getAttribute(A.island);
  const standalone = id ? claimStandaloneRegion(el, id) : null;
  if (!r && !standalone) return;
  if (r) {
    r.cancel?.();
    regions.delete(el);
  }
  for (const a of [A.island, A.hydrate, A.hydrated, A.state]) el.removeAttribute(a);
}
"#)]
extern "C" {
    fn nv_island_vocabulary(
        island: &str,
        hydrate: &str,
        hydrated: &str,
        state: &str,
        event: &str,
        src: &str,
    );
    #[allow(clippy::too_many_arguments)]
    fn nv_island_sync(
        owner: u32,
        el: &web_sys::Element,
        app: &str,
        src: &str,
        instance: &str,
        config: &str,
        trigger: u8,
        trigger_name: &str,
        generation: u32,
        suspended: bool,
    );
    fn nv_island_unmount_el(el: &web_sys::Element);
    fn nv_island_reset_owner(owner: u32);
    fn nv_region_sync(owner: u32, el: &web_sys::Element, id: &str, trigger: u8, trigger_name: &str);
    fn nv_region_remove(el: &web_sys::Element);
}

/// Hands the JS controller the [`attr`] vocabulary (once), so no name is spelled twice.
fn vocabulary() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        nv_island_vocabulary(
            attr::ISLAND,
            attr::HYDRATE,
            attr::HYDRATED,
            attr::STATE,
            attr::HYDRATED_EVENT,
            attr::SRC,
        );
    });
}

/// The [`nativeview_island::Island`] row's fields the controller syncs.
pub(crate) struct IslandSync<'a> {
    pub app: &'a str,
    pub src: &'a str,
    pub instance: &'a str,
    pub config: &'a str,
    pub trigger: IslandTrigger,
    pub generation: u32,
    pub suspended: bool,
}

pub(crate) fn sync_island(owner: u32, el: &web_sys::Element, row: IslandSync<'_>) {
    vocabulary();
    nv_island_sync(
        owner,
        el,
        row.app,
        row.src,
        row.instance,
        row.config,
        row.trigger as u8,
        row.trigger.as_str(),
        row.generation,
        row.suspended,
    );
}

pub(crate) fn unmount_island(el: &web_sys::Element) {
    vocabulary();
    nv_island_unmount_el(el);
}

pub(crate) fn sync_region(owner: u32, el: &web_sys::Element, id: &str, trigger: IslandTrigger) {
    vocabulary();
    nv_region_sync(owner, el, id, trigger as u8, trigger.as_str());
}

pub(crate) fn remove_region(el: &web_sys::Element) {
    vocabulary();
    nv_region_remove(el);
}

/// Tears down every island and region of `owner` (a renderer reset).
pub(crate) fn reset_owner(owner: u32) {
    vocabulary();
    nv_island_reset_owner(owner);
}
