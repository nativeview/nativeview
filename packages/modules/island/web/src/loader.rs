//! Browser island loader. Islands of every module on the page share one record,
//! `document.__nveHost.islands[instance]`; each entry tracks the module URL, the controller
//! returned by `mount_island(mountId, config)` and its lifecycle state (`LifecycleState`:
//! `pending -> mounted <-> paused/resumed -> destroyed`, `failed` on a load error), mirrored on the
//! mount root as `data-nve-island-state`. Wasm-bindgen module inits are memoized per URL, so two
//! islands of the same bundle share one wasm instance.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
const host = () => (document.__nveHost ??= {});
const islands = () => (host().islands ??= {});
const mark = (s, state) => { s.state = state; s.root.dataset.nveIslandState = state; };
function schedule(s, trigger) {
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
    const f = () => { s.cancel(); go(); };
    for (const e of evs) s.root.addEventListener(e, f, true);
    s.cancel = () => { for (const e of evs) s.root.removeEventListener(e, f, true); };
  } else {
    go();
  }
}
async function load(s) {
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
    if (islands()[s.root.id] !== s) {
      mark(s, 'destroyed');
      return;
    }
    s.ctrl = m.mount_island(s.app, s.root.id, s.config);
    mark(s, 'mounted');
    if (s.suspended) { s.ctrl.suspend(); mark(s, 'paused'); }
  } catch (e) {
    if (islands()[s.root.id] === s) mark(s, 'failed');
    console.error('[nve] island ' + s.root.id + ' failed to load', e);
  }
}
function drop(s) {
  s.cancel?.();
  s.cancel = null;
  if (s.ctrl) {
    try { s.ctrl.unmount(); } catch (e) { console.error(e); }
    s.ctrl = null;
  }
  s.root.textContent = '';
  s.root.removeAttribute('data-nve-live');
  mark(s, 'destroyed');
}
export function nve_island_sync(el, app, src, id, config, trigger, generation, suspended) {
  let root = el.querySelector(':scope > [data-nve-root]');
  if (!root) {
    root = document.createElement('div');
    root.setAttribute('data-nve-root', '');
    el.appendChild(root);
  }
  const all = islands();
  if (root.id && root.id !== id && all[root.id]) {
    drop(all[root.id]);
    delete all[root.id];
  }
  root.id = id;
  root.dataset.nveApp = app;
  let s = all[id];
  if (s && (s.app !== app || s.src !== src || s.config !== config || s.root !== root)) {
    drop(s);
    s = null;
  }
  if (!s) {
    s = all[id] = { app, src, config, trigger, generation, suspended, root, ctrl: null, cancel: null, state: '' };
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
    if (s.ctrl) { s.ctrl.reset(); mark(s, s.suspended ? 'paused' : 'mounted'); }
  }
  if (s.suspended !== suspended) {
    s.suspended = suspended;
    if (s.ctrl) {
      suspended ? s.ctrl.suspend() : s.ctrl.resume();
      mark(s, suspended ? 'paused' : 'resumed');
    }
  }
}
export function nve_island_unmount(id) {
  const all = islands();
  const s = all[id];
  if (!s) return;
  drop(s);
  delete all[id];
}
"#)]
extern "C" {
    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name = nve_island_sync)]
    pub(crate) fn sync(
        el: &web_sys::Element,
        app: &str,
        src: &str,
        instance: &str,
        config: &str,
        trigger: u8,
        generation: u32,
        suspended: bool,
    );
    #[wasm_bindgen(js_name = nve_island_unmount)]
    pub(crate) fn unmount(instance: &str);
}
