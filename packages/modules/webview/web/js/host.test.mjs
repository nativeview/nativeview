// Behaviour of `webview/web/js/host.js` on Node with stubbed `HTMLIFrameElement`, `document`,
// `window`, and `MutationObserver` (run by `nativeview-codegen`'s `web_host_js_typecheck`).
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';

import {
  WEBVIEW_BIND_EVENT,
  WEBVIEW_CONTENT_HEIGHT_ATTR,
  WEBVIEW_CONTENT_HEIGHT_EVENT,
  WEBVIEW_CONTENT_HEIGHT_MSG_TYPE,
  WEBVIEW_INITIAL_URL_ATTR,
  WEBVIEW_MEASURE_HEIGHT_ATTR,
  WEBVIEW_REFERRER_POLICY_ATTR,
  WEBVIEW_SANDBOX_POLICY_ATTR,
  WEBVIEW_SESSION_ATTR,
  clampMessageBody,
  createWebViewHost,
  parseContentHeightMessage,
  sanitizeAllowAttr,
  sanitizeContentHeightPx,
  sanitizeSandboxAttr,
  validateDataPartition,
  validateReferrerPolicy,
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
    this.cssProps = new Map();
    this.attrLog = [];
    this.style = {
      setProperty: (k, v) => { this.cssProps.set(k, v); },
      removeProperty: (k) => { this.cssProps.delete(k); },
    };
    this._contentDocument = null;
    this._throwCrossOrigin = false;
    this.contentWindow = {
      postMessage: (msg, origin) => { this.posted.push([msg, origin]); },
      location: { reload: () => { this.reloads += 1; } },
    };
  }
  get contentDocument() {
    if (this._throwCrossOrigin) throw new DOMException('Blocked a frame with origin', 'SecurityError');
    return this._contentDocument;
  }
  getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; }
  setAttribute(k, v) {
    const s = String(v);
    this.attrs.set(k, s);
    this.attrLog.push(['set', k, s]);
    if (k === 'src') this.srcWrites.push(s);
    if (k === 'srcdoc') this.srcdocWrites.push(s);
  }
  removeAttribute(k) { this.attrs.delete(k); this.attrLog.push(['rm', k]); }
  get src() { return this.attrs.get('src') ?? ''; }
  set src(v) { this.setAttribute('src', v); }
  get srcdoc() { return this.attrs.get('srcdoc') ?? ''; }
  set srcdoc(v) { this.setAttribute('srcdoc', v); }
}

let doc;
let win;
let observers;
let resizeObservers;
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
  resizeObservers = [];
  class FakeMutationObserver {
    constructor(cb) { this.cb = cb; this.active = false; observers.push(this); }
    observe() { this.active = true; }
    disconnect() { this.active = false; }
    trigger() { if (this.active) this.cb([], this); }
  }
  class FakeResizeObserver {
    constructor(cb) { this.cb = cb; this.active = false; this.targets = []; resizeObservers.push(this); }
    observe(target) { this.active = true; this.targets.push(target); }
    disconnect() { this.active = false; this.targets = []; }
    trigger() { if (this.active) this.cb([], this); }
  }
  originalGlobals = {
    document: Object.getOwnPropertyDescriptor(globalThis, 'document'),
    window: Object.getOwnPropertyDescriptor(globalThis, 'window'),
    HTMLIFrameElement: Object.getOwnPropertyDescriptor(globalThis, 'HTMLIFrameElement'),
    MutationObserver: Object.getOwnPropertyDescriptor(globalThis, 'MutationObserver'),
    ResizeObserver: Object.getOwnPropertyDescriptor(globalThis, 'ResizeObserver'),
  };
  Object.defineProperty(globalThis, 'document', { value: doc, configurable: true, writable: true });
  Object.defineProperty(globalThis, 'window', { value: win, configurable: true, writable: true });
  Object.defineProperty(globalThis, 'HTMLIFrameElement', { value: FakeIframeElement, configurable: true, writable: true });
  Object.defineProperty(globalThis, 'MutationObserver', { value: FakeMutationObserver, configurable: true, writable: true });
  Object.defineProperty(globalThis, 'ResizeObserver', { value: FakeResizeObserver, configurable: true, writable: true });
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

test('embed policy allow/sandbox/referrerpolicy sanitizers reject injection and honor session overrides', () => {
  assert.equal(
    sanitizeAllowAttr('fullscreen; autoplay; clipboard-write; picture-in-picture; encrypted-media'),
    'fullscreen; autoplay; clipboard-write; picture-in-picture; encrypted-media',
  );
  assert.equal(sanitizeAllowAttr(''), '');
  for (const bad of ['camera', 'autoplay; microphone', 'autoplay" onload="alert(1)', 'autoplay\nfullscreen', 'autoplay; ']) {
    assert.equal(sanitizeAllowAttr(bad), null, `must reject allow ${JSON.stringify(bad)}`);
  }

  assert.equal(sanitizeSandboxAttr('allow-popups allow-scripts allow-forms'), 'allow-popups allow-scripts allow-forms');
  assert.equal(sanitizeSandboxAttr(''), '');
  for (const bad of ['allow-top-navigation', 'allow-scripts" onerror="1', 'allow-unknown', 'allow-scripts\n']) {
    assert.equal(sanitizeSandboxAttr(bad), null, `must reject sandbox ${JSON.stringify(bad)}`);
  }

  assert.equal(validateReferrerPolicy('strict-origin-when-cross-origin'), 'strict-origin-when-cross-origin');
  for (const bad of ['', 'ORIGIN', 'no-referrer" onload="1', 'always']) {
    assert.equal(validateReferrerPolicy(bad), null, `must reject referrerpolicy ${JSON.stringify(bad)}`);
  }

  const { events } = recorder();
  const host = createWebViewHost(events, rt);

  // Configured custom sandbox + referrerpolicy + allow preserved on normal session.
  const sNormal = host.createSession(A, cfg({ ephemeral: false, javascriptEnabled: true }));
  const frame = new FakeIframeElement({
    [WEBVIEW_SESSION_ATTR]: String(sNormal),
    [WEBVIEW_SANDBOX_POLICY_ATTR]: 'allow-scripts allow-forms allow-popups allow-same-origin',
    [WEBVIEW_REFERRER_POLICY_ATTR]: 'origin-when-cross-origin',
    allow: 'fullscreen; autoplay',
  });
  dispatchBind(frame);
  assert.equal(frame.getAttribute('sandbox'), 'allow-scripts allow-forms allow-popups allow-same-origin');
  assert.equal(frame.getAttribute('referrerpolicy'), 'origin-when-cross-origin');
  assert.equal(frame.getAttribute('allow'), 'fullscreen; autoplay');

  // Ephemeral session ALWAYS strips allow-same-origin even if configured in data-nv-webview-sandbox!
  const sEph = host.createSession(A, cfg({ ephemeral: true, javascriptEnabled: false }));
  frame.setAttribute(WEBVIEW_SESSION_ATTR, String(sEph));
  dispatchBind(frame);
  assert.equal(frame.getAttribute('sandbox'), 'allow-forms allow-popups');
  assert.equal(frame.getAttribute('credentialless'), '');

  // Security (P1 #2): closeSession must blank src/srcdoc BEFORE relaxing sandbox or stripping credentialless.
  host.loadHtml(A, sEph, '<script>alert(1)</script>', null);
  frame.attrLog.length = 0;
  host.closeSession(A, sEph);
  const blankIdx = frame.attrLog.findIndex(([op, k, v]) => op === 'set' && k === 'src' && v === 'about:blank');
  const rmSrcdocIdx = frame.attrLog.findIndex(([op, k]) => op === 'rm' && k === 'srcdoc');
  const sandboxRelaxIdx = frame.attrLog.findIndex(([op, k]) => op === 'set' && k === 'sandbox');
  const rmCredIdx = frame.attrLog.findIndex(([op, k]) => op === 'rm' && k === 'credentialless');
  assert.ok(rmSrcdocIdx >= 0 && blankIdx >= 0, 'closeSession must remove srcdoc and blank src');
  assert.ok(blankIdx < sandboxRelaxIdx && blankIdx < rmCredIdx, 'untrusted content must be blanked BEFORE relaxing sandbox/credentialless');

  // Tampered/injected DOM attributes fail closed to safe defaults and drop bad `allow`.
  const sNoJs = host.createSession(A, cfg({ ephemeral: true, javascriptEnabled: false }));
  frame.setAttribute(WEBVIEW_SESSION_ATTR, String(sNoJs));
  frame.setAttribute(WEBVIEW_SANDBOX_POLICY_ATTR, 'allow-top-navigation " onload="alert(1)');
  frame.setAttribute(WEBVIEW_REFERRER_POLICY_ATTR, 'bad-policy');
  frame.setAttribute('allow', 'camera; autoplay');
  dispatchBind(frame);
  assert.equal(frame.getAttribute('sandbox'), 'allow-forms', 'tampered sandbox falls back to default minus JS');
  assert.equal(frame.getAttribute('referrerpolicy'), 'no-referrer');
  assert.equal(frame.getAttribute('allow'), null, 'disallowed allow attribute must be removed');

  host.dispose();
  assert.equal(win.liveListeners, 0);
});

test('content-height measurement supports same-origin ResizeObserver, cross-origin fail-closed, coalescing, and cleanup', async () => {
  assert.equal(sanitizeContentHeightPx(480.2), 481);
  assert.equal(sanitizeContentHeightPx(0), null);
  assert.equal(sanitizeContentHeightPx(-5), null);
  assert.equal(sanitizeContentHeightPx(Number.NaN), null);
  assert.equal(sanitizeContentHeightPx(999_999), null);
  assert.equal(parseContentHeightMessage({ type: WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height: 320 }, utf8ByteLen), 320);
  assert.equal(parseContentHeightMessage('{"height":410.4,"type":"nv:webview:height"}', utf8ByteLen), 411);
  assert.equal(parseContentHeightMessage({ type: WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height: 320, extra: true }, utf8ByteLen), null);
  assert.equal(parseContentHeightMessage({ type: 'other', height: 320 }, utf8ByteLen), null);
  assert.equal(parseContentHeightMessage(Object.assign(new Date(), { type: WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height: 320 }), utf8ByteLen), null);
  const protoTrap = Object.create({ type: WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height: 320 });
  assert.equal(parseContentHeightMessage(protoTrap, utf8ByteLen), null);
  const utf8Over = `{"type":"nv:webview:height","height":100}${' '.repeat(250)}`;
  assert.equal(parseContentHeightMessage(utf8Over, utf8ByteLen), null);

  const { events, log } = recorder();
  const host = createWebViewHost(events, rt);

  // 1. Bound session with same-origin contentDocument + ResizeObserver live updates + fractional dedupe.
  const sid = host.createSession(A, cfg({ initialUrl: 'https://nv.dev/same-origin' }));
  const sameOriginFrame = new FakeIframeElement({
    src: 'https://nv.dev/same-origin',
    [WEBVIEW_SESSION_ATTR]: String(sid),
    [WEBVIEW_MEASURE_HEIGHT_ATTR]: '1',
  });
  const docEl = { scrollHeight: 360.2 };
  const bodyEl = { scrollHeight: 320 };
  sameOriginFrame._contentDocument = { documentElement: docEl, body: bodyEl };
  const heightEvents = [];
  sameOriginFrame.addEventListener(WEBVIEW_CONTENT_HEIGHT_EVENT, (ev) => {
    heightEvents.push(ev.detail?.heightPx);
  });

  dispatchBind(sameOriginFrame);
  assert.equal(sameOriginFrame.getAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR), '361');
  assert.equal(sameOriginFrame.cssProps.get('--nv-webview-content-height'), '361px');
  assert.deepEqual(heightEvents, [361]);
  assert.deepEqual(log, [['message', A, sid, '{"type":"nv:webview:height","height":361}']]);
  assert.equal(resizeObservers.length, 1);
  assert.equal(resizeObservers[0].active, true);

  // Fractional resize rounding to the same ceiled integer deduplicates with 0 extra emits.
  docEl.scrollHeight = 360.9;
  resizeObservers[0].trigger();
  assert.deepEqual(heightEvents, [361]);
  assert.equal(log.length, 1);

  // ResizeObserver fires when document grows -> updates attr, CSS var, event, and session message.
  bodyEl.scrollHeight = 720;
  resizeObservers[0].trigger();
  assert.equal(sameOriginFrame.getAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR), '720');
  assert.deepEqual(heightEvents, [361, 720]);
  assert.deepEqual(log.at(-1), ['message', A, sid, '{"type":"nv:webview:height","height":720}']);

  // 2. Hostile postMessage height burst (alternating 400/401 x 20) coalesces to 1 update per tick!
  const logBeforeBurst = log.length;
  const evBeforeBurst = heightEvents.length;
  for (let i = 0; i < 20; i += 1) {
    const spam = new Event('message');
    Object.assign(spam, { source: sameOriginFrame.contentWindow, data: { type: WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height: i % 2 === 0 ? 400 : 401 } });
    win.dispatchEvent(spam);
  }
  await Promise.resolve();
  assert.equal(heightEvents.length, evBeforeBurst + 1, 'height spam burst must coalesce into 1 DOM event');
  assert.equal(log.length, logBeforeBurst + 1, 'height spam burst must coalesce into 1 FFI message');
  assert.equal(sameOriginFrame.getAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR), '401');

  // 3. Cross-origin iframe throwing SecurityError fails closed and still accepts authenticated postMessage.
  const crossFrame = new FakeIframeElement({
    [WEBVIEW_INITIAL_URL_ATTR]: 'https://third-party.example/widget',
    [WEBVIEW_MEASURE_HEIGHT_ATTR]: '1',
  });
  crossFrame._throwCrossOrigin = true;
  dispatchBind(crossFrame);
  assert.equal(crossFrame.getAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR), null, 'cross-origin scrollHeight must fail closed');

  // Spoofed window source is ignored.
  const spoofed = new Event('message');
  Object.assign(spoofed, { source: {}, data: { type: WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height: 500 } });
  win.dispatchEvent(spoofed);
  await Promise.resolve();
  assert.equal(crossFrame.getAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR), null);

  // Oversized height bomb from authentic source is rejected.
  const bomb = new Event('message');
  Object.assign(bomb, { source: crossFrame.contentWindow, data: { type: WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height: 1e9 } });
  win.dispatchEvent(bomb);
  await Promise.resolve();
  assert.equal(crossFrame.getAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR), null);

  // Valid postMessage from authentic source updates measured height cleanly.
  const validMsg = new Event('message');
  Object.assign(validMsg, { source: crossFrame.contentWindow, data: { type: WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height: 540 } });
  win.dispatchEvent(validMsg);
  await Promise.resolve();
  assert.equal(crossFrame.getAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR), '540');

  // P1 #1: Disabling measurement clears --nv-webview-content-height even if Rust already removed the attr!
  sameOriginFrame.removeAttribute(WEBVIEW_MEASURE_HEIGHT_ATTR);
  sameOriginFrame.removeAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR);
  dispatchBind(sameOriginFrame);
  assert.equal(sameOriginFrame.cssProps.has('--nv-webview-content-height'), false, 'CSS custom property must be removed even if attribute was pre-removed');
  assert.equal(resizeObservers[0].active, false);

  // P2 #3: Disconnected iframe never registers into measuredIframes.
  const detached = new FakeIframeElement({ [WEBVIEW_MEASURE_HEIGHT_ATTR]: '1' });
  detached.isConnected = false;
  dispatchBind(detached);
  assert.equal(detached.liveListeners, 0);

  // Disconnecting cross-origin measured iframe detaches lazy window message listener after session closes.
  host.closeSession(A, sid);
  assert.equal(win.liveListeners, 1, 'window listener remains while session-less measured iframe is connected');
  crossFrame.isConnected = false;
  observers.forEach((o) => o.trigger());
  assert.equal(win.liveListeners, 0, 'window listener detaches once all sessions and measured iframes detach');

  host.dispose();
  assert.equal(doc.liveListeners, 0);
  assert.equal(win.liveListeners, 0);
  assert.ok(resizeObservers.every((ro) => !ro.active));
});
