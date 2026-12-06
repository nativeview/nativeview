// Behaviour of `host.js` on a scripted fake browser (run by `nativeview-codegen`'s
// `web_host_js_typecheck`): snapshots and their clamps, the DPR re-arm without `resize`, stale
// listeners, the font probe, locale normalization, events, `dispose()` cleanup, and no `window`.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { createSystemEnvHost } from './host.js';

const STATUS = { Ok: 0 };

/** A scripted browser: media features, DPR, probe font sizes, listeners and DOM nodes. */
function fakeBrowser() {
  const env = {
    media: new Set(),
    dpr: 1,
    mediumPx: 16,
    applePx: 0,
    appleSupported: false,
    language: 'en-US',
    ua: 'Mozilla/5.0 (Macintosh)',
    windowListeners: new Map(),
    mqls: [],
    nodes: new Set(),
    observers: [],
  };
  const listen = (map, type, fn) => (map.get(type) ?? map.set(type, new Set()).get(type)).add(fn);
  const unlisten = (map, type, fn) => map.get(type)?.delete(fn);
  globalThis.window = {
    get devicePixelRatio() {
      return env.dpr;
    },
    matchMedia(query) {
      const listeners = new Map();
      const mql = {
        query,
        get matches() {
          const m = /^\(resolution: (.+)dppx\)$/.exec(query);
          return m ? Number(m[1]) === env.dpr : env.media.has(query);
        },
        addEventListener: (t, f) => listen(listeners, t, f),
        removeEventListener: (t, f) => unlisten(listeners, t, f),
        live: () => listeners.get('change')?.size ?? 0,
        fire: () => [...(listeners.get('change') ?? [])].forEach((f) => f({ matches: mql.matches, media: query })),
      };
      env.mqls.push(mql);
      return mql;
    },
    addEventListener: (t, f) => listen(env.windowListeners, t, f),
    removeEventListener: (t, f) => unlisten(env.windowListeners, t, f),
    getComputedStyle: (el) => ({ fontSize: `${el.style.cssText.includes('apple') ? env.applePx : env.mediumPx}px` }),
  };
  const body = {
    appendChild(el) {
      env.nodes.add(el);
      el.parentNode = body;
    },
  };
  globalThis.document = {
    body,
    documentElement: body,
    createElement: () => {
      const el = {
        style: { cssText: '' },
        attrs: {},
        setAttribute(k, v) {
          el.attrs[k] = v;
        },
        remove() {
          env.nodes.delete(el);
        },
      };
      return el;
    },
  };
  globalThis.CSS = { supports: (prop, value) => env.appleSupported && prop === 'font' && value === '-apple-system-body' };
  globalThis.ResizeObserver = class {
    constructor(cb) {
      this.cb = cb;
      this.targets = new Set();
      env.observers.push(this);
    }
    observe(el) {
      this.targets.add(el);
    }
    disconnect() {
      this.targets.clear();
    }
  };
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: {
      get language() {
        return env.language;
      },
      get userAgent() {
        return env.ua;
      },
      platform: 'MacIntel',
      maxTouchPoints: 0,
    },
  });
  env.fire = (type) => [...(env.windowListeners.get(type) ?? [])].forEach((f) => f({ type }));
  env.windowListenerCount = () => [...env.windowListeners.values()].reduce((n, s) => n + s.size, 0);
  env.liveMqls = () => env.mqls.filter((m) => m.live() > 0).map((m) => m.query);
  env.dprMql = () => env.mqls.filter((m) => m.query.includes('dppx') && m.live() > 0);
  return env;
}

function recorder() {
  const log = [];
  return {
    log,
    events: {
      themeChanged: (s) => (log.push(['theme', s]), 0),
      localeChanged: (l) => (log.push(['locale', l]), 0),
    },
  };
}

const host = (events) => createSystemEnvHost(events, /** @type {any} */ (STATUS));

test('theme snapshot: media flags, accent, DPR and font scale with their clamps', () => {
  const env = fakeBrowser();
  const h = host(undefined);
  assert.deepEqual(h.getTheme(), {
    colorScheme: 1,
    contrast: 0,
    reducedMotion: false,
    reducedTransparency: false,
    accentRgba: 0x007affff,
    fontScaleX1000: 1000,
    scaleFactorX100: 100,
  });
  env.media = new Set(['(prefers-color-scheme: dark)', '(prefers-reduced-motion: reduce)', '(prefers-reduced-transparency: reduce)']);
  assert.deepEqual([h.getTheme().colorScheme, h.getTheme().contrast, h.getTheme().reducedMotion, h.getTheme().reducedTransparency], [2, 0, true, true]);
  env.media = new Set(['(forced-colors: active)']);
  assert.equal(h.getTheme().contrast, 1, 'forced colors alone is high contrast');
  env.media = new Set(['(prefers-contrast: more)']);
  assert.equal(h.getTheme().contrast, 1);
  for (const [dpr, x100] of [[1.5, 150], [2.625, 263], [0, 100], [-2, 100], [Number.NaN, 100], [Infinity, 100], [0.001, 1], [1000, 0xffff]]) {
    env.dpr = dpr;
    assert.equal(h.getTheme().scaleFactorX100, x100, `dpr ${dpr}`);
  }
  for (const [px, x1000] of [[20, 1250], [12, 750], [4, 500], [100, 3500], [0, 1000], [Number.NaN, 1000]]) {
    env.mediumPx = px;
    assert.equal(h.getTheme().fontScaleX1000, x1000, `medium ${px}px`);
  }
  h.dispose();
});

test('Safari -apple-system-body overrides the medium font size only when it deviates more', () => {
  const env = fakeBrowser();
  env.appleSupported = true;
  env.applePx = 26; // 2.0x of the 13px macOS default
  const h = host(undefined);
  assert.equal(h.getTheme().fontScaleX1000, 2000);
  env.mediumPx = 12; // 0.75x: a smaller deviation than 2.0x
  assert.equal(h.getTheme().fontScaleX1000, 2000);
  env.applePx = 13; // Dynamic Type at its default: the browser's 0.75x survives
  assert.equal(h.getTheme().fontScaleX1000, 750);
  env.ua = 'Mozilla/5.0 (iPhone)';
  env.applePx = 34; // 2.0x of the 17px iOS default
  assert.equal(h.getTheme().fontScaleX1000, 2000);
  h.dispose();
  assert.equal(env.nodes.size, 0, 'both probes removed');
});

test('locale: BCP-47 normalization, direction, clock and fallbacks', () => {
  const env = fakeBrowser();
  const h = host(undefined);
  const cases = [
    ['de-DE', 'de-DE', 'de', 'DE', 0],
    ['he-IL', 'he-IL', 'he', 'IL', 1],
    ['ar', 'ar', 'ar', '', 1],
    ['fa-IR', 'fa-IR', 'fa', 'IR', 1],
    ['zh-Hant-TW', 'zh-TW', 'zh', 'TW', 0],
    ['es-419', 'es-419', 'es', '419', 0],
    ['EN-us', 'en-US', 'en', 'US', 0],
    ['', 'en-US', 'en', 'US', 0],
    ['en_US.UTF-8', 'en-US', 'en', 'US', 0],
  ];
  for (const [raw, tag, language, region, dir] of cases) {
    env.language = raw;
    const l = h.getLocale();
    assert.deepEqual([l.tag, l.language, l.region, l.textDirection], [tag, language, region, dir], raw);
    assert.equal(l.timezone, Intl.DateTimeFormat().resolvedOptions().timeZone);
    assert.equal(typeof l.uses24hClock, 'boolean');
  }
  h.dispose();
});

test('DPR change re-arms the resolution query without resize; stale queries are detached', () => {
  const env = fakeBrowser();
  const { log, events } = recorder();
  const h = host(events);
  assert.deepEqual(env.dprMql().map((m) => m.query), ['(resolution: 1dppx)']);
  const first = env.dprMql()[0];
  env.dpr = 2;
  first.fire();
  assert.deepEqual(log.map(([k, s]) => [k, s.scaleFactorX100]), [['theme', 200]]);
  assert.deepEqual(env.dprMql().map((m) => m.query), ['(resolution: 2dppx)']);
  first.fire(); // detached: nothing
  assert.equal(log.length, 1);
  env.dpr = 3;
  env.dprMql()[0].fire();
  assert.deepEqual(log.map(([, s]) => s.scaleFactorX100), [200, 300]);
  // `resize` fallback (Blink fires no change for emulated DPR) re-arms too; same DPR only polls.
  env.dpr = 1.25;
  env.fire('resize');
  assert.deepEqual(log.map(([, s]) => s.scaleFactorX100), [200, 300, 125]);
  assert.deepEqual(env.dprMql().map((m) => m.query), ['(resolution: 1.25dppx)']);
  env.fire('resize');
  assert.equal(log.length, 3, 'resize at the same DPR and font size emits nothing');
  h.dispose();
});

test('media, font and language changes emit fresh snapshots', () => {
  const env = fakeBrowser();
  const { log, events } = recorder();
  const h = host(events);
  env.media.add('(prefers-color-scheme: dark)');
  env.mqls.find((m) => m.query === '(prefers-color-scheme: dark)').fire();
  assert.equal(log.at(-1)[1].colorScheme, 2);
  const [ro] = env.observers;
  assert.equal(ro.targets.size, 1, 'observes the medium probe');
  ro.cb();
  assert.equal(log.length, 1, 'unchanged font scale emits nothing');
  env.mediumPx = 24;
  ro.cb();
  assert.equal(log.at(-1)[1].fontScaleX1000, 1500);
  env.language = 'ar-EG';
  env.fire('languagechange');
  assert.deepEqual(log.at(-1), ['locale', { ...h.getLocale(), tag: 'ar-EG', textDirection: 1 }]);
  h.dispose();
});

test('without ResizeObserver a resize polls the font scale', () => {
  const env = fakeBrowser();
  delete globalThis.ResizeObserver;
  const { log, events } = recorder();
  const h = host(events);
  env.mediumPx = 32;
  env.fire('resize');
  assert.equal(log.at(-1)[1].fontScaleX1000, 2000);
  h.dispose();
});

test('dispose removes every listener, observer and probe; later browser events emit nothing', () => {
  const env = fakeBrowser();
  env.appleSupported = true;
  const { log, events } = recorder();
  const h = host(events);
  assert.equal(env.liveMqls().length, 6, '5 media queries + the DPR query');
  assert.equal(env.windowListenerCount(), 2, 'resize + languagechange');
  assert.equal(env.nodes.size, 2);
  const [ro] = env.observers;
  const mqls = [...env.mqls];
  h.dispose();
  assert.deepEqual(env.liveMqls(), []);
  assert.equal(env.windowListenerCount(), 0);
  assert.equal(env.nodes.size, 0);
  assert.equal(ro.targets.size, 0);
  env.dpr = 2;
  mqls.forEach((m) => m.fire());
  ro.cb();
  assert.deepEqual(log, []);
  h.dispose(); // idempotent
});

test('without window / document (worker, SSR) the host answers defaults', () => {
  for (const k of ['window', 'document', 'CSS', 'ResizeObserver']) delete globalThis[k];
  const h = host(recorder().events);
  assert.equal(h.getTheme().scaleFactorX100, 100);
  assert.equal(h.getTheme().fontScaleX1000, 1000);
  assert.equal(h.getTheme().colorScheme, 1);
  h.dispose();
});
