// App-scene leg of `driver.mjs`: `WebAppScene` + the shipped `web/js/host.js` on a fake DOM (PWA
// with Document PiP and popovers), then a second wasm instance in an extension popup, then the
// call cost against the replaced `inline_js` glue.
import { readFileSync } from 'node:fs';

const tick = () => new Promise((r) => setTimeout(r, 0));

/** Minimal DOM element: attributes, listeners, children, popover state. */
class FakeElement {
  constructor() { this.id = ''; this.style = {}; this.attrs = {}; this.listeners = {}; this.children = []; this.parent = null; this.open = false; }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  addEventListener(t, f) { (this.listeners[t] ??= []).push(f); }
  dispatch(t, ev = {}) { for (const f of this.listeners[t] ?? []) f(ev); }
  appendChild(c) { c.parent = this; this.children.push(c); return c; }
  remove() { if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this); this.parent = null; this.open = false; }
  showPopover() { this.open = true; }
  hidePopover() { if (!this.open) throw new Error('InvalidStateError'); this.open = false; }
  matches(sel) { return sel === ':popover-open' && this.open; }
  focus() { state.focused = this; }
}

const find = (root, id) => root.id === id ? root : root.children.map((c) => find(c, id)).find(Boolean) ?? null;
const makeDoc = () => {
  const doc = { title: '', body: new FakeElement(), documentElement: new FakeElement(), createElement: () => new FakeElement() };
  doc.getElementById = (id) => find(doc.body, id);
  return doc;
};
const makeWin = (target, features) => ({
  target, features, document: makeDoc(), closed: false, size: null, listeners: {},
  close() { this.closed = true; }, focus() { state.focused = this; }, resizeTo(w, h) { this.size = [w, h]; },
  addEventListener(t, f) { (this.listeners[t] ??= []).push(f); },
  dispatch(t) { for (const f of this.listeners[t] ?? []) f({}); },
});

const state = { windows: [], pip: [], badges: [], extBadges: [], blockPopups: false, focused: null, windowFocus: 0 };

export async function runAppScene(m, ok) {
  m.take_log();
  globalThis.HTMLElement = FakeElement;
  globalThis.CSS = { supports: () => true };
  Object.assign(globalThis.document, makeDoc());
  Object.assign(globalThis.window, {
    location: { protocol: 'https:' },
    open: (_url, target, features) => { if (state.blockPopups) return null; const w = makeWin(target, features); state.windows.push(w); return w; },
    focus: () => { state.windowFocus += 1; },
    documentPictureInPicture: { requestWindow: (opts) => new Promise((resolve, reject) => state.pip.push({ opts, resolve, reject })) },
    screen: { width: 1920, height: 1080, availLeft: 0, availTop: 25, availWidth: 1920, availHeight: 1055 },
    visualViewport: { offsetLeft: 0, offsetTop: 0, width: 1440, height: 900 },
    devicePixelRatio: 2,
  });
  Object.assign(globalThis.navigator, {
    setAppBadge: (n) => { state.badges.push(n === undefined ? 'flag' : n); return Promise.resolve(); },
    clearAppBadge: () => { state.badges.push('clear'); return Promise.reject(new Error('swallowed')); },
  });
  const log = () => m.take_log().join('|');
  const id = (r) => { const n = /^Ok\((\d+)\)$/.exec(r); ok(n, 'opened: ' + r); return n ? Number(n[1]) : 0; };
  const body = () => document.body.children;

  m.scene_new();
  const caps = m.scene_caps();
  ok(['supports_multi_surface: true', 'supports_pip: true', 'supports_anchored_flyout: true', 'supports_app_badge: true', 'supports_status_item_anchor: false', 'supports_accessory_mode: false'].every((s) => caps.includes(s)), 'caps ' + caps);
  ok(m.scene_presence(false) === 'Ok(())|Err(Unsupported)', 'standard presence / quit: ' + m.scene_presence(false));
  ok(m.scene_presence(true).startsWith('Err(Unsupported)'), 'accessory presence');
  ok(m.scene_badge('42') === 'Ok(())' && m.scene_badge(' 9+ ') === 'Ok(())' && m.scene_badge('9007199254740992') === 'Ok(())' && m.scene_badge(undefined) === 'Ok(())', 'badges');
  await tick();
  ok(m.scene_progress(), 'all progress variants are accepted without overwriting the badge');
  ok(JSON.stringify(state.badges) === '[42,"flag","flag","clear"]', 'navigator badge count / flag / clear: ' + JSON.stringify(state.badges));
  ok(m.scene_badge('a\0b').startsWith('Err(InvalidArg'), 'badge validated in Rust');

  let d = m.scene_displays();
  ok(d.includes('work_width: 1440.0') && d.includes('scale_factor: 2.0') && d.includes('bounds_width: 1920.0'), 'displays from visualViewport: ' + d);
  window.visualViewport = null;
  window.screen = { width: 0, height: NaN, availLeft: 0, availTop: 25, availWidth: 1920, availHeight: 1055 };
  window.devicePixelRatio = undefined;
  d = m.scene_displays();
  ok(d.includes('work_y: 25.0') && d.includes('bounds_width: 1024.0') && d.includes('bounds_height: 768.0') && d.includes('scale_factor: 1.0'), 'display fallbacks: ' + d);
  window.visualViewport = { offsetLeft: 0, offsetTop: 0, width: 1440, height: 900 };

  // Primary: the page itself.
  const primary = id(m.scene_open('primary', 'main', 'Main', 0, false, false));
  ok(m.scene_title(primary, 'Renamed') === 'Ok(())' && document.title === 'Renamed', 'primary title -> document.title');
  ok(m.scene_focus(primary) === 'Ok(())' && state.windowFocus === 1, 'primary focus -> window.focus');
  ok(m.scene_bounds(primary, 0, 0, 10, 10) === 'Err(Unsupported)', 'a page cannot move its window');
  ok(log() === `scene ${primary} Opened|scene ${primary} Focused`, 'primary events');

  // Transient popover that hibernates on light dismiss.
  const flyout = id(m.scene_open('popover', 'menu', 'Menu', primary, true, true));
  let el = body().at(-1);
  ok(el.attrs.popover === 'auto' && el.open && el.id.endsWith(`-${flyout}`) && el.style.width === '200px', 'transient popover shown: ' + JSON.stringify(el.attrs) + el.id);
  ok(m.scene_bounds(flyout, 30.4, 40.6, 120, 0.2) === 'Ok(())' && el.style.left === '30px' && el.style.top === '41px' && el.style.height === '1px', 'popover bounds: ' + JSON.stringify(el.style));
  ok(m.scene_title(flyout, 'x') === 'Err(Unsupported)', 'popovers have no title');
  m.take_log();
  el.dispatch('toggle', { newState: 'open' });
  el.dispatch('toggle', { newState: 'closed' });
  ok(log() === `scene ${flyout} DismissedOutside|scene ${flyout} Hibernated|scene ${flyout} Hibernated`, 'light dismiss hibernates: ' + log());
  ok(!body().includes(el) && m.scene_count() === 2, 'dismissed popover removed, surface kept');
  el.dispatch('toggle', { newState: 'closed' });
  ok(log() === '', 'stale toggle is silent');
  ok(m.scene_open('popover', 'menu', 'Menu', primary, true, true) === `Ok(${flyout})`, 'reopen wakes the same surface');
  const woken = body().at(-1);
  ok(woken !== el && woken.open && woken.style.left === '30px', 'woken popover keeps the latest bounds: ' + JSON.stringify(woken.style));
  ok(log() === `scene ${flyout} Normal|scene ${flyout} Shown|scene ${flyout} Focused`, 'wake events');
  ok(m.scene_close(flyout, false) === 'Ok(())' && !body().includes(woken) && !woken.open, 'close hibernates and hides');
  ok(m.scene_close(flyout, true) === 'Ok(())' && m.scene_count() === 1, 'forced close');
  woken.dispatch('toggle', { newState: 'closed' });
  ok(log() === `scene ${flyout} Hibernated|scene ${flyout} Hibernated|scene ${flyout} Closed`, 'close events, closed popover silent');

  // Manual popover closed with its parent window.
  const settingsWin = id(m.scene_open('window', 'settings', 'Settings', 0, false, false));
  const win = state.windows.at(-1);
  ok(win.features.includes('width=640') && win.features.includes('height=480') && win.document.title === 'Settings', 'window.open features + title');
  ok(win.document.getElementById(`nv-popup-root-${win.target.slice('nv-surface-'.length)}`) !== null, 'popup mount root');
  const pinned = id(m.scene_open('popover', 'pinned', 'Pinned', settingsWin, false, false));
  const pinnedEl = body().at(-1);
  ok(pinnedEl.attrs.popover === 'manual', 'manual popover');
  ok(m.scene_title(settingsWin, 'Prefs') === 'Ok(())' && win.document.title === 'Prefs', 'window title');
  ok(m.scene_bounds(settingsWin, 0, 0, 500.6, 300) === 'Ok(())' && win.size.join() === '501,300', 'window resizeTo');
  ok(m.scene_focus(settingsWin) === 'Ok(())' && state.focused === win, 'window focus');
  m.take_log();
  win.closed = true;
  win.dispatch('beforeunload');
  const closedLog = log();
  ok(closedLog === `scene ${pinned} Closed|scene ${settingsWin} Closed`, 'browser-closed window closes its anchored popover (cascade post-order): ' + closedLog);
  ok(!body().includes(pinnedEl) && m.scene_count() === 1, 'child popover removed from the DOM');
  win.dispatch('beforeunload');
  ok(log() === '', 'second beforeunload silent');

  state.blockPopups = true;
  ok(m.scene_open('window', 'blocked', 'B', 0, false, false) === 'Err(PermissionDenied)' && m.scene_count() === 1, 'popup blocker');
  state.blockPopups = false;

  // Hibernated window: torn down, title kept, realized again on wake.
  const panel = id(m.scene_open('window', 'panel', 'Panel', 0, false, true));
  const panelWin = state.windows.at(-1);
  ok(m.scene_hibernate(panel, true) === 'Ok(())' && panelWin.closed, 'hibernate closes the window');
  ok(m.scene_title(panel, 'Later') === 'Ok(())' && m.scene_bounds(panel, 0, 0, 300, 200) === 'Ok(())', 'title / bounds while hibernated are kept');
  ok(m.scene_hibernate(panel, false) === 'Ok(())' && state.windows.at(-1) !== panelWin, 'wake reopens');
  const reopened = state.windows.at(-1);
  ok(reopened.document.title === 'Later' && reopened.features.includes('width=300'), 'reopened with the kept title / bounds: ' + reopened.features);
  panelWin.dispatch('beforeunload');
  ok(!log().includes('Closed'), 'the torn-down window is silent');

  // Document PiP: pending, resolved, closed by the browser, rejected, superseded.
  const pip = id(m.scene_open('pip', 'player', 'Player', 0, false, false));
  ok(state.pip.length === 1 && state.pip[0].opts.width === 420, 'requestWindow pending');
  ok(m.scene_title(pip, 'Video') === 'Ok(())', 'title while pending');
  const pipWin = makeWin('pip', '');
  state.pip[0].resolve(pipWin);
  await tick();
  ok(pipWin.document.title === 'Video' && pipWin.document.body.children.length === 1, 'pip mounted with the latest title');
  m.take_log();
  pipWin.dispatch('pagehide');
  ok(log() === `scene ${pip} Closed`, 'pip pagehide closes');
  const denied = id(m.scene_open('pip', 'p2', 'P2', 0, false, false));
  state.pip[1].reject(Object.assign(new Error('no activation'), { name: 'NotAllowedError' }));
  await tick();
  ok(log() === `scene ${denied} Opened|scene ${denied} Closed`, 'rejected requestWindow closes: ' + log());
  const late = id(m.scene_open('pip', 'p3', 'P3', 0, false, false));
  ok(m.scene_close(late, true) === 'Ok(())', 'close while pending');
  const lateWin = makeWin('late', '');
  state.pip[2].resolve(lateWin);
  await tick();
  ok(lateWin.closed, 'a window granted after close is closed at once');

  // Spy on the host's surface record to read the spec it keeps.
  const mapSet = Map.prototype.set;
  let kept = null;
  Map.prototype.set = function (k, v) { if (v?.spec) kept = v.spec; return mapSet.call(this, k, v); };
  const withProps = m.scene_open_with_props();
  Map.prototype.set = mapSet;
  ok(/^Ok\(\d+\)$/.test(withProps), 'open with props: ' + withProps);
  ok(kept?.initialProps instanceof Uint8Array && kept.initialProps.reduce((a, b) => a + b, 0) === 10, 'host-kept initial_props are a copy: ' + kept?.initialProps);

  // Bench (popover realized for the bounds legs).
  const bench = id(m.scene_open('popover', 'bench', 'Bench', primary, false, false));
  const N = 200_000;
  const perCall = (f, ...a) => {
    f(N, ...a);
    const t0 = process.hrtime.bigint();
    ok(f(N, ...a) === N, 'loop result');
    return Number(process.hrtime.bigint() - t0) / N;
  };
  const rows = [
    ['app-scene capabilities: WebAppScene -> generated glue (cached probe)', perCall(m.caps_glue_loop)],
    ['app-scene capabilities: replaced inline_js (probe per call)', perCall(m.caps_inline_loop)],
    ['app-scene set_surface_bounds: WebAppScene (validate + WindowManager + glue)', perCall(m.bounds_scene_loop, bench)],
    ['app-scene set_surface_bounds: generated glue only', perCall(m.bounds_glue_loop, bench)],
    ['app-scene set_surface_bounds: replaced inline_js', perCall(m.bounds_inline_loop, bench)],
  ];
  for (const [k, v] of rows) console.log(`BENCH ${k}: ${v.toFixed(1)} ns/call`);

  const before = state.windows.filter((w) => !w.closed).length;
  m.take_log();
  m.scene_drop();
  ok(state.windows.every((w) => w.closed) && before > 0, 'dropping the scene closes its windows');
  ok(!body().some((c) => c.id.startsWith('nv-flyout-root-')), 'and removes its popovers');

  // A second wasm instance on the same page, inside an extension popup.
  globalThis.chrome = { action: { setBadgeText: (d) => { state.extBadges.push(d.text); return Promise.reject(new Error('swallowed')); } }, runtime: {} };
  window.location = { protocol: 'chrome-extension:' };
  const ext = await import('./pkg/nv_glue_e2e.js?extension');
  ext.initSync({ module: readFileSync(new URL('./pkg/nv_glue_e2e_bg.wasm', import.meta.url)) });
  ext.scene_new();
  ok(ext.scene_caps().includes('supports_status_item_anchor: true'), 'extension caps');
  ok(ext.scene_badge('3') === 'Ok(())' && ext.scene_badge(undefined) === 'Ok(())', 'extension badge');
  await tick();
  ok(state.extBadges.join() === '3,', 'action.setBadgeText: ' + state.extBadges.join());
  const popup = /^Ok\((\d+)\)$/.exec(ext.scene_open('status', 'popup', 'Popup', 0, false, false));
  ok(popup && document.documentElement.style.width === '800px' && document.documentElement.style.height === '600px', 'popup document clamped to 800x600');
  ok(ext.scene_intrinsic(Number(popup?.[1]), 120.4, 80) === 'Ok(Size2f { width: 120.4, height: 80.0 })' && document.documentElement.style.width === '120px', 'intrinsic popup size');
  const extPrimary = /^Ok\((\d+)\)$/.exec(ext.scene_open('primary', 'main', 'Main', 0, false, false));
  ext.scene_open('popover', 'menu', 'Menu', Number(extPrimary?.[1]), true, false);
  const extEl = body().at(-1);
  ok(/^nv-flyout-root-2-\d+$/.test(extEl.id), 'DOM ids are distinct per wasm instance: ' + extEl.id);
  ext.scene_drop();
  delete globalThis.chrome;
}
