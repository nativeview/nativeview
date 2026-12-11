// Behaviour of `webview/web/js/host.js` on Node with stubbed `HTMLIFrameElement`, `document`,
// `window`, and `MutationObserver` (run by `nativeview-codegen`'s `web_host_js_typecheck`).
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';

import {
  WEBVIEW_BIND_EVENT,
  WEBVIEW_INITIAL_URL_ATTR,
  WEBVIEW_SESSION_ATTR,
  clampMessageBody,
  createWebViewHost,
  validateDataPartition,
  validateWebViewUrl,
} from './host.js';
import { NvWebviewPolicy } from './nv_webview_policy.generated.js';
import { utf8ByteLen } from '../../../../core/host-ts/src/codec/utf8.ts';
import { ownedSession } from '../../../../core/host-ts/src/runtime/direct_hybrid.ts';

const S = Object.freeze({ Ok: 0, Unsupported: -2, PermissionDenied: -3, InvalidArg: -4, NotFound: -5, InternalError: -9 });
const rt = Object.freeze({
  ...S,
  fail: (code, message) => Object.assign(new Error(message), { code }),
  fromDomError: (_err, fallback) => Object.assign(new Error('dom'), { code: fallback }),
  utf8ByteLen,
  ownedSession,
});
const A = 1n | (1n << 32n);
const B = 2n | (1n << 32n);

class CountingTarget extends EventTarget {
  constructor() {
    super();
    this.liveListeners = 0;
  }
  addEventListener(type, fn, opts) {
    this.liveListeners += 1;
    super.addEventListener(type, fn, opts);
  }
  removeEventListener(type, fn, opts) {
    this.liveListeners -= 1;
    super.removeEventListener(type, fn, opts);
  }
}

class FakeIframeElement extends CountingTarget {
  constructor(attrs = {}) {
    super();
    this.attrs = new Map(Object.entries(attrs));
    this.isConnected = true;
    this.srcWrites = [];
    this.srcdocWrites = [];
    this.posted = [];
    this.reloads = 0;
    this.contentWindow = {
      postMessage: (msg, origin) => { this.posted.push([msg, origin]); },
      location: { reload: () => { this.reloads += 1; } },
    };
  }
  getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; }
  setAttribute(k, v) {
    const s = String(v);
    this.attrs.set(k, s);
    if (k === 'src') this.srcWrites.push(s);
    if (k === 'srcdoc') this.srcdocWrites.push(s);
  }
  removeAttribute(k) { this.attrs.delete(k); }
  get src() { return this.attrs.get('src') ?? ''; }
  set src(v) { this.setAttribute('src', v); }
  get srcdoc() { return this.attrs.get('srcdoc') ?? ''; }
  set srcdoc(v) { this.setAttribute('srcdoc', v); }
}

let doc;
let win;
let observers;
let originalGlobals;

beforeEach(() => {
  doc = new CountingTarget();
  doc.iframes = [];
  doc.querySelector = (sel) => {
    const m = /data-nv-webview-session="(\d+)"/.exec(sel);
    if (!m) return null;
    return doc.iframes.find((f) => f.getAttribute(WEBVIEW_SESSION_ATTR) === m[1]) ?? null;
  };
  win = new CountingTarget();
  observers = [];
  class FakeMutationObserver {
    constructor(cb) { this.cb = cb; this.active = false; observers.push(this); }
    observe() { this.active = true; }
    disconnect() { this.active = false; }
    trigger() { if (this.active) this.cb([], this); }
  }
  originalGlobals = {
    document: Object.getOwnPropertyDescriptor(globalThis, 'document'),
    window: Object.getOwnPropertyDescriptor(globalThis, 'window'),
    HTMLIFrameElement: Object.getOwnPropertyDescriptor(globalThis, 'HTMLIFrameElement'),
    MutationObserver: Object.getOwnPropertyDescriptor(globalThis, 'MutationObserver'),
  };
  Object.defineProperty(globalThis, 'document', { value: doc, configurable: true, writable: true });
  Object.defineProperty(globalThis, 'window', { value: win, configurable: true, writable: true });
  Object.defineProperty(globalThis, 'HTMLIFrameElement', { value: FakeIframeElement, configurable: true, writable: true });
  Object.defineProperty(globalThis, 'MutationObserver', { value: FakeMutationObserver, configurable: true, writable: true });
});

afterEach(() => {
  for (const [k, desc] of Object.entries(originalGlobals)) {
    if (desc) Object.defineProperty(globalThis, k, desc);
    else delete globalThis[k];
  }
});

const recorder = () => {
  const log = [];
  const events = new Proxy({}, { get: (_t, name) => (...args) => { log.push([name, ...args]); return 0; } });
  return { events, log };
};
const cfg = (over = {}) => ({
  initialUrl: 'https://nv.dev/embed',
  allowsBackForward: true,
  javascriptEnabled: true,
  userAgent: null,
  dataPartition: null,
  ephemeral: false,
  ...over,
});
const errCode = (fn) => {
  try { fn(); } catch (e) { return e.code; }
  return 0;
};
const dispatchBind = (iframe) => {
  const ev = new Event(WEBVIEW_BIND_EVENT);
  Object.defineProperty(ev, 'target', { value: iframe });
  doc.dispatchEvent(ev);
};

test('URL allowlist and UTF-8 message clamping enforce NvWebviewPolicy', () => {
  assert.equal(validateWebViewUrl('  HTTPS://nv.dev/docs', utf8ByteLen), 'HTTPS://nv.dev/docs');
  assert.equal(validateWebViewUrl('about:blank', utf8ByteLen), 'about:blank');
  assert.equal(validateWebViewUrl('http://localhost:8080/a b', utf8ByteLen), 'http://localhost:8080/a b');
  for (const bad of ['', '   ', 'javascript:alert(1)', 'data:text/html,hi', 'file:///etc/passwd', 'vbscript:1', '//evil.example/x', 'https://a b.com/', 'https://nv.dev/\n']) {
    assert.equal(validateWebViewUrl(bad, utf8ByteLen), null, `should reject ${JSON.stringify(bad)}`);
  }
  assert.equal(validateWebViewUrl(`https://nv.dev/${'a'.repeat(NvWebviewPolicy.webviewMaxUrlBytes)}`, utf8ByteLen), null);
  assert.equal(clampMessageBody('hello😀world', 7), 'hello', 'must not split 4-byte emoji');
  assert.equal(clampMessageBody('hello😀world', 9), 'hello😀');
});

test('sandbox errors, unmounted NotFound, cross-surface oracle, and lazy window message listener', () => {
  const { events, log } = recorder();
  const host = createWebViewHost(events, rt);
  assert.equal(win.liveListeners, 0, 'window message listener must stay detached when 0 sessions exist');

  const caps = host.capabilities(A);
  assert.equal(caps.supported, true);
  assert.equal(caps.supportsPostMessage, true);
  assert.equal(caps.supportsLoadHtml, true);
  assert.equal(caps.supportsEvaluateScript, false);
  assert.equal(caps.supportsHistoryQuery, false);

  assert.equal(errCode(() => host.createSession(A, cfg({ initialUrl: 'data:text/html,x' }))), S.InvalidArg);

  const s1 = host.createSession(A, cfg({ initialUrl: 'https://nv.dev/a' }));
  assert.equal(win.liveListeners, 1, 'window message listener attaches lazily on first session');
  assert.equal(log.length, 0, 'pre-mount createSession must not emit premature loadStart');

  // Foreign surface gets NotFound BEFORE arg validation.
  assert.equal(errCode(() => host.navigate(B, s1, 'javascript:alert(1)')), S.NotFound);
  assert.equal(errCode(() => host.postMessage(B, s1, 'x'.repeat(NvWebviewPolicy.webviewMaxMessageBytes + 1))), S.NotFound);

  // Unmounted session returns NotFound for postMessage, history, and evaluateScript.
  assert.equal(errCode(() => host.postMessage(A, s1, 'hi')), S.NotFound);
  assert.equal(errCode(() => host.goBack(A, s1)), S.NotFound);
  assert.equal(errCode(() => host.goForward(A, s1)), S.NotFound);
  assert.equal(errCode(() => host.evaluateScript(A, s1, '1+1', 1)), S.NotFound);

  // Mount iframe with matching SSR src: zero reload!
  const frame = new FakeIframeElement({ src: 'https://nv.dev/a', [WEBVIEW_SESSION_ATTR]: String(s1) });
  dispatchBind(frame);
  assert.deepEqual(frame.srcWrites, [], 'SSR-matching src must be adopted without rewriting src');
  assert.equal(host.navigationState(A, s1).attached, true);
  assert.equal(host.navigationState(A, s1).isLoading, false);

  // Rival connected iframe cannot steal session (1-to-1 lock).
  const rival = new FakeIframeElement({ [WEBVIEW_SESSION_ATTR]: String(s1) });
  dispatchBind(rival);
  assert.equal(rival.liveListeners, 0);

  // Mounted sandbox-blocked ops return PermissionDenied; postMessage delivers.
  assert.equal(errCode(() => host.goBack(A, s1)), S.PermissionDenied);
  assert.equal(errCode(() => host.goForward(A, s1)), S.PermissionDenied);
  assert.equal(errCode(() => host.evaluateScript(A, s1, '1+1', 2)), S.PermissionDenied);
  host.postMessage(A, s1, 'ping');
  assert.deepEqual(frame.posted, [['ping', '*']]);
  assert.equal(errCode(() => host.postMessage(A, s1, 'x'.repeat(NvWebviewPolicy.webviewMaxMessageBytes + 1))), S.InvalidArg);

  // Inbound window message filtered strictly by ev.source === iframe.contentWindow.
  const foreignMsg = new Event('message');
  Object.assign(foreignMsg, { source: {}, data: 'spoofed' });
  win.dispatchEvent(foreignMsg);
  const realMsg = new Event('message');
  Object.assign(realMsg, { source: frame.contentWindow, data: { ok: true } });
  win.dispatchEvent(realMsg);
  assert.deepEqual(log, [['message', A, s1, '{"ok":true}']]);

  // Navigate + load event updates navigation state & emits loadStart / loadEnd.
  host.navigate(A, s1, 'https://nv.dev/b');
  assert.equal(host.navigationState(A, s1).isLoading, true);
  assert.deepEqual(log.at(-1), ['loadStart', A, s1, 'https://nv.dev/b']);
  frame.dispatchEvent(new Event('load'));
  assert.equal(host.navigationState(A, s1).isLoading, false);
  assert.equal(host.navigationState(A, s1).progressBps, 10_000);
  assert.deepEqual(log.at(-1), ['loadEnd', A, s1, 'https://nv.dev/b', false, false]);

  // Teardown closes session, detaches listeners, and removes window message listener.
  host.onSurfaceTeardown(A);
  assert.equal(errCode(() => host.currentUrl(A, s1)), S.NotFound);
  assert.equal(frame.liveListeners, 0);
  assert.equal(win.liveListeners, 0, 'window message listener detaches when last session closes');
  assert.ok(observers.every((o) => !o.active));
  host.dispose();
  assert.equal(doc.liveListeners, 0);
});

test('session-less initial URL adoption skips redundant writes and null-owner events are suppressed', () => {
  const { events, log } = recorder();
  const host = createWebViewHost(events, rt);

  const ssrFrame = new FakeIframeElement({
    src: 'https://nv.dev/docs',
    [WEBVIEW_INITIAL_URL_ATTR]: 'https://nv.dev/docs',
  });
  dispatchBind(ssrFrame);
  assert.deepEqual(ssrFrame.srcWrites, [], 'matching initial URL must not rewrite SSR src');

  ssrFrame.setAttribute(WEBVIEW_INITIAL_URL_ATTR, 'https://nv.dev/next');
  dispatchBind(ssrFrame);
  assert.deepEqual(ssrFrame.srcWrites, ['https://nv.dev/next']);

  const sNull = host.createSession(0n, cfg({ initialUrl: 'https://nv.dev/null' }));
  const nullFrame = new FakeIframeElement({ [WEBVIEW_SESSION_ATTR]: String(sNull) });
  dispatchBind(nullFrame);
  host.navigate(0n, sNull, 'https://nv.dev/null2');
  nullFrame.dispatchEvent(new Event('load'));
  assert.deepEqual(log, [], 'null-owner session must never emit events');

  host.dispose();
  assert.equal(win.liveListeners, 0);
});

test('closing a session or invalidating initial_url clears stale srcdoc and src', () => {
  const { events } = recorder();
  const host = createWebViewHost(events, rt);

  // 1. Unbound iframe with valid initial_url -> invalidating initial_url clears stale src.
  const frame = new FakeIframeElement({ [WEBVIEW_INITIAL_URL_ATTR]: 'https://nv.dev/start' });
  dispatchBind(frame);
  assert.equal(frame.getAttribute('src'), 'https://nv.dev/start');
  frame.removeAttribute(WEBVIEW_INITIAL_URL_ATTR);
  dispatchBind(frame);
  assert.equal(frame.getAttribute('src'), null, 'clearing initial_url must remove previously written src');

  // 2. Active session with loadHtml(srcdoc) -> closeSession + sid=0 without valid initial_url clears srcdoc.
  const sid = host.createSession(A, cfg({ initialUrl: 'about:blank' }));
  frame.setAttribute(WEBVIEW_SESSION_ATTR, String(sid));
  dispatchBind(frame);
  host.loadHtml(A, sid, '<h1>inline</h1>', null);
  assert.equal(frame.getAttribute('srcdoc'), '<h1>inline</h1>');

  host.closeSession(A, sid);
  frame.removeAttribute(WEBVIEW_SESSION_ATTR);
  frame.setAttribute(WEBVIEW_INITIAL_URL_ATTR, 'javascript:alert(1)');
  dispatchBind(frame);
  assert.equal(frame.getAttribute('srcdoc'), null, 'closing session with invalid initial_url must clear srcdoc');
  assert.equal(frame.getAttribute('src'), null, 'closing session with invalid initial_url must clear src');

  // 3. Active session with loadHtml(srcdoc) -> closeSession + sid=0 with valid initial_url replaces srcdoc with src.
  const sid2 = host.createSession(A, cfg({ initialUrl: 'about:blank' }));
  frame.removeAttribute(WEBVIEW_INITIAL_URL_ATTR);
  frame.setAttribute(WEBVIEW_SESSION_ATTR, String(sid2));
  dispatchBind(frame);
  host.loadHtml(A, sid2, '<p>second</p>', null);
  assert.equal(frame.getAttribute('srcdoc'), '<p>second</p>');

  host.closeSession(A, sid2);
  frame.removeAttribute(WEBVIEW_SESSION_ATTR);
  frame.setAttribute(WEBVIEW_INITIAL_URL_ATTR, 'https://nv.dev/after-close');
  dispatchBind(frame);
  assert.equal(frame.getAttribute('srcdoc'), null, 'restoring valid initial_url after closeSession must remove srcdoc');
  assert.equal(frame.getAttribute('src'), 'https://nv.dev/after-close');

  host.dispose();
  assert.equal(win.liveListeners, 0);
});

test('dataPartition validation and ephemeral iframe sandbox isolation', () => {
  assert.equal(NvWebviewPolicy.webviewMaxDataPartitionBytes, 128);
  assert.equal(validateDataPartition('origin_a-1.0'), 'origin_a-1.0');
  assert.equal(validateDataPartition('a'.repeat(128)), 'a'.repeat(128));
  assert.equal(validateDataPartition('a'.repeat(129)), null);
  for (const bad of ['', '.', '..', 'a..b', 'a/b', 'a\\b', 'bad id', 'bad:id', 'é']) {
    assert.equal(validateDataPartition(bad), null, `should reject partition ${JSON.stringify(bad)}`);
  }

  const { events } = recorder();
  const host = createWebViewHost(events, rt);

  assert.equal(errCode(() => host.createSession(A, cfg({ dataPartition: '../escape' }))), S.InvalidArg);
  assert.equal(errCode(() => host.createSession(A, cfg({ dataPartition: '' }))), S.InvalidArg);

  const sPart = host.createSession(A, cfg({ dataPartition: 'tenant-a', ephemeral: false }));
  assert.ok(sPart > 0);

  const sEph = host.createSession(A, cfg({ dataPartition: null, ephemeral: true, javascriptEnabled: true }));
  const ephFrame = new FakeIframeElement({
    sandbox: 'allow-scripts allow-same-origin allow-forms',
    [WEBVIEW_SESSION_ATTR]: String(sEph),
  });
  dispatchBind(ephFrame);
  assert.equal(ephFrame.getAttribute('sandbox'), 'allow-scripts allow-forms', 'ephemeral must strip allow-same-origin');
  assert.equal(ephFrame.getAttribute('referrerpolicy'), 'no-referrer');
  assert.equal(ephFrame.getAttribute('credentialless'), '', 'ephemeral must set credentialless');

  const sEphNoJs = host.createSession(A, cfg({ ephemeral: true, javascriptEnabled: false }));
  const noJsFrame = new FakeIframeElement({
    sandbox: 'allow-scripts allow-same-origin',
    [WEBVIEW_SESSION_ATTR]: String(sEphNoJs),
  });
  dispatchBind(noJsFrame);
  assert.equal(noJsFrame.getAttribute('sandbox'), 'allow-forms', 'ephemeral with JS disabled must strip allow-scripts too');
  assert.equal(noJsFrame.getAttribute('credentialless'), '');

  // Full resync on the same mounted iframe re-applies session sandbox if externally reset.
  noJsFrame.setAttribute('sandbox', 'allow-scripts allow-forms');
  dispatchBind(noJsFrame);
  assert.equal(noJsFrame.getAttribute('sandbox'), 'allow-forms', 'resync must re-enforce JS-disabled sandbox');
  assert.equal(noJsFrame.getAttribute('credentialless'), '');

  // Rebinding the iframe to a non-ephemeral JS-enabled session cleanly resets sandbox and removes credentialless.
  noJsFrame.setAttribute(WEBVIEW_SESSION_ATTR, String(sPart));
  dispatchBind(noJsFrame);
  assert.equal(noJsFrame.getAttribute('sandbox'), 'allow-scripts allow-forms', 'rebind to JS-enabled session restores allow-scripts');
  assert.equal(noJsFrame.getAttribute('credentialless'), null, 'rebind to non-ephemeral session removes credentialless');

  // Non-ephemeral JS-disabled session still strips allow-scripts and keeps credentialless unset.
  const sNoJs = host.createSession(A, cfg({ ephemeral: false, javascriptEnabled: false }));
  noJsFrame.setAttribute(WEBVIEW_SESSION_ATTR, String(sNoJs));
  dispatchBind(noJsFrame);
  assert.equal(noJsFrame.getAttribute('sandbox'), 'allow-forms');
  assert.equal(noJsFrame.getAttribute('credentialless'), null);

  // Switching back to session_id=0 resets sandbox to default and clears credentialless.
  noJsFrame.removeAttribute(WEBVIEW_SESSION_ATTR);
  dispatchBind(noJsFrame);
  assert.equal(noJsFrame.getAttribute('sandbox'), 'allow-scripts allow-forms');
  assert.equal(noJsFrame.getAttribute('credentialless'), null);

  host.dispose();
  assert.equal(win.liveListeners, 0);
});
