import assert from 'node:assert/strict';
import test from 'node:test';

import {
  WEB_SPLASH_ELEMENT_ID,
  WEB_SPLASH_HOLD_ATTR,
  WEB_SPLASH_IMAGE_ID,
  WEB_SPLASH_STYLE_ID,
  createSplashHost,
  isValidSplashExit,
  notifyFirstFrame,
} from './host.js';

function makeRuntime() {
  return {
    Unsupported: -2,
    PermissionDenied: -3,
    InvalidArg: -4,
    IoError: -7,
    fail(code, message) {
      const err = new Error(message);
      err.code = code;
      return err;
    },
    fromDomError(err, fallback) {
      const out = new Error(String(err));
      out.code = fallback;
      return out;
    },
  };
}

function makeFakeDom({
  hasOverlay = true,
  hold = 'first-frame',
  iconRect = { left: 340, top: 240, width: 120, height: 120 },
  viewport = { width: 800, height: 600 },
  reducedMotion = false,
  supportsAnimate = true,
} = {}) {
  const nodes = new Map();
  const animations = [];

  if (hasOverlay) {
    const attrs = new Map([[WEB_SPLASH_HOLD_ATTR, hold]]);
    const overlay = {
      id: WEB_SPLASH_ELEMENT_ID,
      style: { pointerEvents: '' },
      getAttribute: (name) => attrs.get(name) ?? null,
      remove() {
        nodes.delete(WEB_SPLASH_ELEMENT_ID);
        nodes.delete(WEB_SPLASH_IMAGE_ID);
      },
      animate: supportsAnimate
        ? (keyframes, options) => {
            let resolveFinished;
            const finished = new Promise((resolve) => {
              resolveFinished = resolve;
            });
            const anim = {
              keyframes,
              options,
              finished,
              cancelled: false,
              finishNow() {
                resolveFinished(anim);
              },
              cancel() {
                anim.cancelled = true;
              },
            };
            animations.push(anim);
            return anim;
          }
        : undefined,
    };
    const style = {
      id: WEB_SPLASH_STYLE_ID,
      remove() {
        nodes.delete(WEB_SPLASH_STYLE_ID);
      },
    };
    nodes.set(WEB_SPLASH_ELEMENT_ID, overlay);
    nodes.set(WEB_SPLASH_STYLE_ID, style);
    if (iconRect) {
      nodes.set(WEB_SPLASH_IMAGE_ID, {
        id: WEB_SPLASH_IMAGE_ID,
        getBoundingClientRect: () => iconRect,
      });
    }
  }

  const doc = {
    documentElement: { clientWidth: viewport.width, clientHeight: viewport.height },
    getElementById: (id) => nodes.get(id) ?? null,
  };
  const win = {
    innerWidth: viewport.width,
    innerHeight: viewport.height,
    matchMedia: (query) => ({
      matches: query.includes('prefers-reduced-motion') ? reducedMotion : false,
    }),
  };

  return { doc, win, nodes, animations };
}

async function withFakeDom(opts, fn) {
  const dom = makeFakeDom(opts);
  const origDoc = Object.getOwnPropertyDescriptor(globalThis, 'document');
  const origWin = Object.getOwnPropertyDescriptor(globalThis, 'window');
  Object.defineProperty(globalThis, 'document', {
    configurable: true,
    writable: true,
    value: dom.doc,
  });
  Object.defineProperty(globalThis, 'window', {
    configurable: true,
    writable: true,
    value: dom.win,
  });
  try {
    return await fn(dom);
  } finally {
    if (origDoc) Object.defineProperty(globalThis, 'document', origDoc);
    else delete globalThis.document;
    if (origWin) Object.defineProperty(globalThis, 'window', origWin);
    else delete globalThis.window;
  }
}

test('missing #nv-splash reports Hidden and empty icon rect', async () => {
  const rt = makeRuntime();
  await withFakeDom({ hasOverlay: false, viewport: { width: 1024, height: 768 } }, () => {
    const host = createSplashHost(undefined, rt);
    assert.equal(host.state(), 3);
    assert.deepEqual(host.metrics(), {
      visible: false,
      hasIconRect: false,
      iconX: 0,
      iconY: 0,
      iconWidth: 0,
      iconHeight: 0,
      viewportWidth: 1024,
      viewportHeight: 768,
    });
    assert.equal(notifyFirstFrame(), false);
    host.dispose();
  });
});

test('first-frame auto-hides unless prevented or data-nv-splash-hold=manual', async () => {
  const rt = makeRuntime();

  await withFakeDom({ hold: 'first-frame' }, ({ nodes }) => {
    const host = createSplashHost(undefined, rt);
    assert.equal(host.state(), 1);
    assert.equal(notifyFirstFrame(), true);
    assert.equal(host.state(), 3);
    assert.equal(nodes.has(WEB_SPLASH_ELEMENT_ID), false);
    assert.equal(nodes.has(WEB_SPLASH_STYLE_ID), false);
    host.dispose();
  });

  await withFakeDom({ hold: 'first-frame' }, ({ nodes }) => {
    const host = createSplashHost(undefined, rt);
    host.preventAutoHide();
    assert.equal(notifyFirstFrame(), false);
    assert.equal(host.state(), 1);
    assert.equal(nodes.has(WEB_SPLASH_ELEMENT_ID), true);
    host.dispose();
  });

  await withFakeDom({ hold: 'manual' }, ({ nodes }) => {
    const host = createSplashHost(undefined, rt);
    assert.equal(notifyFirstFrame(), false);
    assert.equal(host.state(), 1);
    assert.equal(nodes.has(WEB_SPLASH_ELEMENT_ID), true);
    host.dispose();
  });
});

test('Instant hide removes DOM synchronously and reports updated metrics', async () => {
  const rt = makeRuntime();
  await withFakeDom(
    { iconRect: { left: 300, top: 200, width: 140, height: 140 }, viewport: { width: 740, height: 540 } },
    ({ nodes }) => {
      const host = createSplashHost(undefined, rt);
      assert.deepEqual(host.metrics(), {
        visible: true,
        hasIconRect: true,
        iconX: 300,
        iconY: 200,
        iconWidth: 140,
        iconHeight: 140,
        viewportWidth: 740,
        viewportHeight: 540,
      });

      host.hide({ kind: 1, durationMs: 0, scaleX1000: 0 });
      assert.equal(host.state(), 3);
      assert.equal(nodes.has(WEB_SPLASH_ELEMENT_ID), false);
      assert.equal(nodes.has(WEB_SPLASH_STYLE_ID), false);
      assert.equal(host.metrics().visible, false);
      host.dispose();
    },
  );
});

test('Fade and ScaleFade run WAAPI animation, transition Visible->Hiding->Hidden, and respect reduced motion', async () => {
  const rt = makeRuntime();

  await withFakeDom({ reducedMotion: false }, async ({ nodes, animations }) => {
    const host = createSplashHost(undefined, rt);
    const overlay = nodes.get(WEB_SPLASH_ELEMENT_ID);
    host.hide({ kind: 3, durationMs: 240, scaleX1000: 1120 });
    assert.equal(host.state(), 2);
    assert.equal(overlay.style.pointerEvents, 'none');
    assert.equal(animations.length, 1);
    assert.deepEqual(animations[0].keyframes, [
      { opacity: 1, transform: 'scale(1)' },
      { opacity: 0, transform: 'scale(1.12)' },
    ]);
    assert.equal(animations[0].options.duration, 240);

    // Idempotent while Hiding.
    host.hide({ kind: 1, durationMs: 0, scaleX1000: 0 });
    assert.equal(host.state(), 2);
    assert.equal(animations.length, 1);

    animations[0].finishNow();
    await animations[0].finished;
    await Promise.resolve();
    assert.equal(host.state(), 3);
    assert.equal(nodes.has(WEB_SPLASH_ELEMENT_ID), false);
    assert.equal(nodes.has(WEB_SPLASH_STYLE_ID), false);
    host.dispose();
  });

  await withFakeDom({ reducedMotion: true }, async ({ animations }) => {
    const host = createSplashHost(undefined, rt);
    host.hide({ kind: 3, durationMs: 200, scaleX1000: 1200 });
    assert.equal(host.state(), 2);
    assert.deepEqual(animations[0].keyframes, [{ opacity: 1 }, { opacity: 0 }]);
    animations[0].finishNow();
    await animations[0].finished;
    await Promise.resolve();
    assert.equal(host.state(), 3);
    host.dispose();
  });

  await withFakeDom({ reducedMotion: false }, async ({ nodes, animations }) => {
    const host = createSplashHost(undefined, rt);
    host.hide({ kind: 2, durationMs: 200, scaleX1000: 0 });
    assert.equal(host.state(), 2);
    host.dispose();
    assert.equal(animations[0].cancelled, true);
    assert.equal(host.state(), 3);
    assert.equal(nodes.has(WEB_SPLASH_ELEMENT_ID), false);
    assert.equal(nodes.has(WEB_SPLASH_STYLE_ID), false);
  });
});

test('invalid SplashExit parameters fail with InvalidArg', async () => {
  const rt = makeRuntime();
  assert.equal(isValidSplashExit({ kind: 1, durationMs: 0, scaleX1000: 0 }), true);
  assert.equal(isValidSplashExit({ kind: 1, durationMs: 50, scaleX1000: 0 }), false);
  assert.equal(isValidSplashExit({ kind: 2, durationMs: 5001, scaleX1000: 0 }), false);
  assert.equal(isValidSplashExit({ kind: 3, durationMs: 240, scaleX1000: 499 }), false);

  await withFakeDom({}, () => {
    const host = createSplashHost(undefined, rt);
    assert.throws(
      () => host.hide({ kind: 1, durationMs: 100, scaleX1000: 0 }),
      (err) => err.code === rt.InvalidArg,
    );
    assert.equal(host.state(), 1);
    host.dispose();
  });
});
