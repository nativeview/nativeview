//! Browser island loader. Islands of every module on the page share one record,
//! `document.__nveHost.islands[instance]`; each entry tracks its `id`, module URL, the controller
//! returned by `mount_island(app, mountId, config)` and its lifecycle state (`LifecycleState`:
//! `pending -> loading -> mounted <-> paused/resumed -> destroyed`, `failed` on a load or control
//! error), mirrored on the mount root as `data-nve-island-state`. Wasm-bindgen module inits are
//! memoized per URL, so two islands of the same bundle share one wasm instance.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
const host = () => (document.__nveHost ??= {});
const islands = () => (host().islands ??= {});
const isCurrent = (s) => islands()[s.id] === s;
const mark = (s, state) => {
  s.state = state;
  if (isCurrent(s)) s.root.dataset.nveIslandState = state;
};
function drainReplay(id) {
  const replay = host().replay;
  if (!replay) return;
  if (typeof replay[id] === 'function') {
    try { replay[id](); } catch (_) {}
  }
  delete replay[id];
}
function schedule(s, trigger) {
  if (s.suspended) {
    mark(s, 'paused');
    return;
  }
  const go = () => { s.cancel = null; load(s); };
  if (trigger === 1 && 'IntersectionObserver' in window) {
    const io = new IntersectionObserver((es) => {
      if (es.some((e) => e.isIntersecting)) { io.disconnect(); go(); }
    }, { rootMargin: '200px' });
    io.observe(s.root);
    s.cancel = () => io.disconnect();
  } else if (trigger === 2) {
    const ric = window.requestIdleCallback;
    const t = ric ? ric(go, { timeout: 2000 }) : setTimeout(go, 200);
    s.cancel = () => (ric ? cancelIdleCallback(t) : clearTimeout(t));
  } else if (trigger === 3) {
    const evs = ['pointerdown', 'focusin', 'keydown'];
    const f = () => { s.cancel?.(); go(); };
    for (const e of evs) s.root.addEventListener(e, f, true);
    s.cancel = () => { for (const e of evs) s.root.removeEventListener(e, f, true); };
  } else {
    go();
  }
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
    console.error('[nve] island ' + s.id + ' failed to load', e);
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
  s.root.removeAttribute('data-nve-live');
  if (isCurrent(s)) s.root.dataset.nveIslandState = 'destroyed';
  s.state = 'destroyed';
}
export function nve_island_sync(owner, el, app, src, id, config, trigger, generation, suspended) {
  let root = el.querySelector(':scope > [data-nve-root]');
  if (!root) {
    root = document.createElement('div');
    root.setAttribute('data-nve-root', '');
    el.appendChild(root);
  }
  const all = islands();
  if (root.id && root.id !== id && all[root.id]) {
    const oldId = root.id;
    drop(all[oldId]);
    delete all[oldId];
  }
  root.id = id;
  root.setAttribute('data-nve-scope', id);
  root.dataset.nveApp = app;
  let s = all[id];
  if (s && (s.owner !== owner || s.app !== app || s.src !== src || s.config !== config || s.root !== root)) {
    drop(s);
    delete all[id];
    s = null;
  }
  if (!s) {
    s = all[id] = {
      owner, id, app, src, config, trigger, generation, suspended,
      pendingReset: false, root, ctrl: null, cancel: null, state: '',
    };
    mark(s, 'pending');
    schedule(s, trigger);
    return;
  }
  if (s.trigger !== trigger && s.state === 'pending') {
    s.trigger = trigger;
    s.cancel?.();
    s.cancel = null;
    schedule(s, trigger);
  }
  if (s.generation !== generation) {
    s.generation = generation;
    if (s.ctrl) {
      try {
        s.ctrl.reset();
        mark(s, s.suspended ? 'paused' : 'mounted');
      } catch (e) {
        mark(s, 'failed');
        console.error('[nve] island ' + s.id + ' reset failed', e);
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
        console.error('[nve] island ' + s.id + ' suspend/resume failed', e);
      }
    } else if (suspended) {
      s.cancel?.();
      s.cancel = null;
      if (s.state === 'pending') mark(s, 'paused');
    } else if (s.state === 'paused') {
      mark(s, 'pending');
      schedule(s, s.trigger);
    }
  }
}
export function nve_island_unmount_el(el) {
  const root = el && el.querySelector(':scope > [data-nve-root]');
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
export function nve_island_reset_owner(owner) {
  const all = islands();
  for (const id of Object.keys(all)) {
    if (all[id]?.owner === owner) {
      drop(all[id]);
      delete all[id];
    }
  }
}
"#)]
extern "C" {
    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name = nve_island_sync)]
    pub(crate) fn sync(
        owner: u32,
        el: &web_sys::Element,
        app: &str,
        src: &str,
        instance: &str,
        config: &str,
        trigger: u8,
        generation: u32,
        suspended: bool,
    );
    #[wasm_bindgen(js_name = nve_island_unmount_el)]
    pub(crate) fn unmount_el(el: &web_sys::Element);
    #[wasm_bindgen(js_name = nve_island_reset_owner)]
    pub(crate) fn reset_owner(owner: u32);
}
