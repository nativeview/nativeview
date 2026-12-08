import assert from 'node:assert/strict';
import test from 'node:test';
import { createWebAuthHost } from './host.js';

function makeRuntime() {
  return {
    Unsupported: -2,
    PermissionDenied: -3,
    InvalidArg: -4,
    Cancelled: -6,
    IoError: -7,
    fail(code, message) {
      const err = new Error(message);
      err.code = code;
      return err;
    },
  };
}

function makeFakeWindow({ origin = 'https://app.example.test', blockPopup = false } = {}) {
  const listeners = new Map();
  let lastPopup = null;
  const win = {
    location: { origin },
    open(url, name, features) {
      if (blockPopup) return null;
      lastPopup = {
        url,
        name,
        features,
        closed: false,
        close() {
          this.closed = true;
        },
      };
      return lastPopup;
    },
    addEventListener(type, fn) {
      const set = listeners.get(type) ?? new Set();
      set.add(fn);
      listeners.set(type, set);
    },
    removeEventListener(type, fn) {
      listeners.get(type)?.delete(fn);
    },
    dispatchMessage(event) {
      for (const fn of [...(listeners.get('message') ?? [])]) {
        fn(event);
      }
    },
    get lastPopup() {
      return lastPopup;
    },
    listenerCount(type) {
      return listeners.get(type)?.size ?? 0;
    },
  };
  return win;
}

test('web-auth host rejects cross-origin, wrong-source, and opaque-origin spoofed messages', async () => {
  const prevWin = globalThis.window;
  const fakeWin = makeFakeWindow();
  globalThis.window = fakeWin;
  try {
    const host = createWebAuthHost(undefined, makeRuntime());
    assert.equal(host.canAuthenticate(), true);

    const pending = host.authenticate(
      {
        url: 'https://idp.example.test/authorize?state=abc',
        callbackScheme: 'nvauth',
        ephemeralSession: true,
      },
      10,
    );

    // Concurrent session must be rejected with InvalidArg (-4).
    await assert.rejects(
      () =>
        host.authenticate(
          {
            url: 'https://idp.example.test/other',
            callbackScheme: 'nvauth',
            ephemeralSession: false,
          },
          11,
        ),
      (err) => err.code === -4,
    );

    // Cross-origin spoofed message must be ignored.
    fakeWin.dispatchMessage({
      origin: 'https://evil.example.test',
      source: fakeWin.lastPopup,
      data: { type: 'nv_web_auth_callback', callbackUrl: 'nvauth://cb?code=spoof' },
    });
    assert.equal(fakeWin.lastPopup.closed, false);

    // Same-origin message from an unrelated iframe/window (`event.source !== popup`) must be ignored.
    fakeWin.dispatchMessage({
      origin: 'https://app.example.test',
      source: { fakeIframe: true },
      data: { type: 'nv_web_auth_callback', callbackUrl: 'nvauth://cb?code=spoof-source' },
    });
    assert.equal(fakeWin.lastPopup.closed, false);

    // Same-origin message with wrong marker must be ignored.
    fakeWin.dispatchMessage({
      origin: 'https://app.example.test',
      source: fakeWin.lastPopup,
      data: { type: 'other_event', callbackUrl: 'nvauth://cb?code=wrong' },
    });
    assert.equal(fakeWin.lastPopup.closed, false);

    // Same-origin valid callback from `popup` completes and cleans up listeners + popup.
    fakeWin.dispatchMessage({
      origin: 'https://app.example.test',
      source: fakeWin.lastPopup,
      data: { type: 'nv_web_auth_callback', callbackUrl: 'nvauth://cb?code=good&state=abc' },
    });

    const result = await pending;
    assert.deepEqual(result, {
      outcome: 1,
      callbackUrl: 'nvauth://cb?code=good&state=abc',
    });
    assert.equal(fakeWin.lastPopup.closed, true);
    assert.equal(fakeWin.listenerCount('message'), 0);

    // Opaque `"null"` page origin must be rejected with PermissionDenied (-3).
    globalThis.window = makeFakeWindow({ origin: 'null' });
    await assert.rejects(
      () =>
        host.authenticate(
          {
            url: 'https://idp.example.test/authorize',
            callbackScheme: 'nvauth',
            ephemeralSession: false,
          },
          12,
        ),
      (err) => err.code === -3,
    );
  } finally {
    globalThis.window = prevWin;
  }
});

test('web-auth host validates RFC 3986 disallowed chars and strict loopback authorities', async () => {
  const prevWin = globalThis.window;
  globalThis.window = makeFakeWindow();
  try {
    const host = createWebAuthHost(undefined, makeRuntime());
    for (const badUrl of [
      'http://@127.0.0.1/oauth',
      'http://127.1/oauth',
      'http://0x7f000001/oauth',
      'https:example.com/no-slashes',
      'https://example.com/"quote',
      'https://example.com/<tag>',
      'https://example.com/a\\b',
      'https://example.com/`cmd`',
      'https://example.com/{brace}',
      'https://example.com/a|b',
      'https://example.com/a^b',
      'https://example.com/\u00A0nbsp',
      'https://example.com/\u200Bzwsp',
      'https://example.com/\u3000ideographic',
    ]) {
      await assert.rejects(
        () =>
          host.authenticate(
            {
              url: badUrl,
              callbackScheme: 'nvauth',
              ephemeralSession: false,
            },
            30,
          ),
        (err) => err.code === -4,
        `expected ${JSON.stringify(badUrl)} to be rejected`,
      );
    }
  } finally {
    globalThis.window = prevWin;
  }
});

test('web-auth host cancelSession resolves Cancelled, cancel(requestId) rejects Cancelled, popup.closed cancels', async () => {
  const prevWin = globalThis.window;
  const fakeWin = makeFakeWindow();
  globalThis.window = fakeWin;
  try {
    const host = createWebAuthHost(undefined, makeRuntime());

    const p1 = host.authenticate(
      {
        url: 'http://127.0.0.1:8080/authorize',
        callbackScheme: 'http',
        ephemeralSession: false,
      },
      20,
    );
    host.cancelSession();
    assert.deepEqual(await p1, { outcome: 2, callbackUrl: null });
    assert.equal(fakeWin.lastPopup.closed, true);

    // Direct-FFI cancel(requestId) rejects with Cancelled (-6) and closes popup.
    const pCancel = host.authenticate(
      {
        url: 'https://idp.example.test/authorize',
        callbackScheme: 'nvauth',
        ephemeralSession: false,
      },
      25,
    );
    host.cancel(25);
    await assert.rejects(() => pCancel, (err) => err.code === -6);
    assert.equal(fakeWin.lastPopup.closed, true);

    const p2 = host.authenticate(
      {
        url: 'https://idp.example.test/authorize',
        callbackScheme: 'nvauth',
        ephemeralSession: false,
      },
      21,
    );
    fakeWin.lastPopup.closed = true;
    assert.deepEqual(await p2, { outcome: 2, callbackUrl: null });
    assert.equal(fakeWin.listenerCount('message'), 0);

    // Blocked popup returns PermissionDenied (-3).
    globalThis.window = makeFakeWindow({ blockPopup: true });
    await assert.rejects(
      () =>
        host.authenticate(
          {
            url: 'https://idp.example.test/authorize',
            callbackScheme: 'nvauth',
            ephemeralSession: false,
          },
          22,
        ),
      (err) => err.code === -3,
    );
  } finally {
    globalThis.window = prevWin;
  }
});
