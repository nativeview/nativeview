// Behaviour of `video/web/js/host.js` on Node with stubbed `HTMLVideoElement`, `document` and
// `MutationObserver` (run by `nativeview-codegen`'s `web_host_js_typecheck`).
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';

import {
  VIDEO_BIND_EVENT,
  VIDEO_INITIAL_SRC_ATTR,
  VIDEO_SESSION_ATTR,
  createVideoHost,
  validateMediaUri,
} from './host.js';
import { NvVideoPolicy } from './nv_video_policy.generated.js';
import { utf8ByteLen } from '../../../../core/host-ts/src/codec/utf8.ts';
import { ownedSession } from '../../../../core/host-ts/src/runtime/direct_hybrid.ts';

const S = Object.freeze({ Ok: 0, Unsupported: -2, PermissionDenied: -3, InvalidArg: -4, NotFound: -5 });
const rt = Object.freeze({
  ...S,
  fail: (code, message) => Object.assign(new Error(message), { code }),
  fromDomError: (_err, fallback) => Object.assign(new Error('dom'), { code: fallback }),
  utf8ByteLen,
  ownedSession,
});
const State = { Idle: 0, Loading: 1, Ready: 2, Playing: 3, Paused: 4, Buffering: 5, Ended: 6, Failed: 7 };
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

class FakeVideoElement extends CountingTarget {
  constructor(attrs = {}) {
    super();
    this.attrs = new Map(Object.entries(attrs));
    this.isConnected = true;
    this.readyState = 0;
    this.currentTime = 0;
    this.duration = 0;
    this.videoWidth = 0;
    this.videoHeight = 0;
    this.muted = false;
    this.loop = false;
    this.volume = 1;
    this.playbackRate = 1;
    this.buffered = { length: 0, end: () => 0 };
    this.error = null;
    this.srcWrites = [];
    this.loads = 0;
    this.plays = 0;
    this.pauses = 0;
    this.playImpl = () => Promise.resolve();
  }
  getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; }
  setAttribute(k, v) { this.attrs.set(k, String(v)); }
  removeAttribute(k) { this.attrs.delete(k); }
  get src() { return this.attrs.get('src') ?? ''; }
  set src(v) { this.attrs.set('src', v); this.srcWrites.push(v); }
  load() { this.loads += 1; }
  play() { this.plays += 1; return this.playImpl(); }
  pause() { this.pauses += 1; }
}

let doc;
let observers;
let originalGlobals;

beforeEach(() => {
  doc = new CountingTarget();
  doc.videos = [];
  doc.querySelector = (sel) => {
    const m = /data-nv-video-session="(\d+)"/.exec(sel);
    if (!m) return null;
    return doc.videos.find((v) => v.getAttribute(VIDEO_SESSION_ATTR) === m[1]) ?? null;
  };
  observers = [];
  class FakeMutationObserver {
    constructor(cb) { this.cb = cb; this.active = false; observers.push(this); }
    observe() { this.active = true; }
    disconnect() { this.active = false; }
    trigger() { if (this.active) this.cb([], this); }
  }
  originalGlobals = {
    document: Object.getOwnPropertyDescriptor(globalThis, 'document'),
    HTMLVideoElement: Object.getOwnPropertyDescriptor(globalThis, 'HTMLVideoElement'),
    MutationObserver: Object.getOwnPropertyDescriptor(globalThis, 'MutationObserver'),
  };
  Object.defineProperty(globalThis, 'document', { value: doc, configurable: true, writable: true });
  Object.defineProperty(globalThis, 'HTMLVideoElement', { value: FakeVideoElement, configurable: true, writable: true });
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
  sourceUri: 'https://cdn.nv.dev/v.mp4',
  autoplay: false,
  muted: false,
  looping: false,
  allowBackgroundAudio: false,
  volume: 1.0,
  playbackRate: 1.0,
  progressIntervalMs: 0,
  ...over,
});
const errCode = (fn) => {
  try { fn(); } catch (e) { return e.code; }
  return 0;
};
const dispatchBind = (video) => {
  const ev = new Event(VIDEO_BIND_EVENT);
  Object.defineProperty(ev, 'target', { value: video });
  doc.dispatchEvent(ev);
};

test('URI, volume, and playback rate validation enforces single-sourced NvVideoPolicy', () => {
  assert.equal(validateMediaUri('  HTTPS://example.com/v.mp4', utf8ByteLen), 'HTTPS://example.com/v.mp4');
  assert.equal(validateMediaUri('blob:https://app.local/123', utf8ByteLen), 'blob:https://app.local/123');
  assert.equal(validateMediaUri('file:///tmp/demo.mp4', utf8ByteLen), 'file:///tmp/demo.mp4');
  assert.equal(validateMediaUri(' /clips/v.mp4?t=1', utf8ByteLen), '/clips/v.mp4?t=1');
  for (const bad of ['', '   ', '/', '//evil.example/v.mp4', '/\\evil.example/v.mp4', 'clips/v.mp4', '/clips/my video.mp4', 'javascript:alert(1)', 'data:video/mp4;base64,AA', 'https://', 'https:///no-host', 'https://a.com/v 1.mp4', 'https://a.com/v\x01.mp4', 'blob:']) {
    assert.equal(validateMediaUri(bad, utf8ByteLen), null, `should reject ${JSON.stringify(bad)}`);
  }
  const oversized = `https://example.com/${'a'.repeat(NvVideoPolicy.videoMaxUriBytes)}`;
  assert.equal(validateMediaUri(oversized, utf8ByteLen), null);

  const host = createVideoHost(recorder().events, rt);
  assert.equal(errCode(() => host.createSession(A, cfg({ sourceUri: 'javascript:alert(1)' }))), S.InvalidArg);
  assert.equal(errCode(() => host.createSession(A, cfg({ volume: Number.NaN }))), S.InvalidArg);
  assert.equal(errCode(() => host.createSession(A, cfg({ playbackRate: -1 }))), S.InvalidArg);

  const sid = host.createSession(A, cfg({ volume: 2.5, playbackRate: 99 }));
  const snap = host.playbackState(A, sid);
  assert.equal(snap.volume, 1.0);
  assert.equal(snap.playbackRate, NvVideoPolicy.videoMaxPlaybackRateTenThousandths / 10_000);
  host.setPlaybackRate(A, sid, 0.001);
  assert.equal(host.playbackState(A, sid).playbackRate, NvVideoPolicy.videoMinPlaybackRateTenThousandths / 10_000);
  host.dispose();
});

test('cross-surface auth oracle, null-owner suppression, and surface teardown', () => {
  const { events, log } = recorder();
  const host = createVideoHost(events, rt);
  const s1 = host.createSession(A, cfg({ autoplay: true }));
  const s2 = host.createSession(B, cfg({ autoplay: false }));
  const sNull = host.createSession(0n, cfg({ autoplay: true }));
  assert.ok(log.every(([, surface]) => surface !== 0n), 'null-owner broadcasts must be suppressed');

  // Foreign surface gets NotFound BEFORE argument validation (zero oracle).
  assert.equal(errCode(() => host.setSource(B, s1, 'javascript:alert(1)')), S.NotFound);
  assert.equal(errCode(() => host.setVolume(B, s1, Number.NaN)), S.NotFound);
  assert.equal(errCode(() => host.setPlaybackRate(B, s1, 0)), S.NotFound);
  assert.equal(errCode(() => host.play(B, s1)), S.NotFound);
  assert.equal(errCode(() => host.pause(B, s1)), S.NotFound);
  assert.equal(errCode(() => host.playbackState(B, s1)), S.NotFound);
  assert.equal(errCode(() => host.closeSession(B, s1)), S.NotFound);

  // Teardown A closes only A's session.
  host.onSurfaceTeardown(A);
  assert.equal(errCode(() => host.playbackState(A, s1)), S.NotFound);
  assert.equal(errCode(() => host.playbackState(B, s2)), 0);
  assert.equal(errCode(() => host.playbackState(0n, sNull)), 0);
  host.dispose();
  assert.equal(doc.liveListeners, 0);
});

test('zero-reload SSR adoption, ready synthesis, synchronous play, and AbortError filtering', async () => {
  const { events, log } = recorder();
  const host = createVideoHost(events, rt);
  const sid = host.createSession(A, cfg({ sourceUri: 'https://cdn.nv.dev/ssr.mp4', autoplay: false }));

  const el = new FakeVideoElement({ src: 'https://cdn.nv.dev/ssr.mp4', [VIDEO_SESSION_ATTR]: String(sid) });
  el.readyState = 2;
  el.duration = 12.5;
  el.videoWidth = 1920;
  el.videoHeight = 1080;
  dispatchBind(el);

  assert.deepEqual(el.srcWrites, [], 'matching SSR src must be adopted without rewriting el.src');
  assert.ok(log.some(([ev, surf, id, dur, w, h]) => ev === 'ready' && surf === A && id === sid && dur === 12500n && w === 1920 && h === 1080));
  assert.equal(host.playbackState(A, sid).state, State.Ready);

  // Synchronous play() + AbortError does NOT fail session; NotAllowedError DOES fail session.
  el.playImpl = () => Promise.reject(Object.assign(new Error('interrupted'), { name: 'AbortError' }));
  host.play(A, sid);
  assert.equal(el.plays, 1, 'play() must be called synchronously');
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(host.playbackState(A, sid).state, State.Playing);

  el.playImpl = () => Promise.reject(Object.assign(new Error('blocked'), { name: 'NotAllowedError' }));
  host.play(A, sid);
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(host.playbackState(A, sid).state, State.Failed);
  assert.ok(log.some(([ev, , id, code]) => ev === 'error' && id === sid && code === -1));

  host.dispose();
  assert.equal(el.liveListeners, 0);
  assert.ok(observers.every((o) => !o.active));
});

test('1-to-1 mount lock, allowBackgroundAudio detach/reattach, and lazy MutationObserver', () => {
  const { events } = recorder();
  const host = createVideoHost(events, rt);
  const sAutoPause = host.createSession(A, cfg({ autoplay: true, allowBackgroundAudio: false }));
  const sBg = host.createSession(A, cfg({ autoplay: true, allowBackgroundAudio: true }));

  const el1 = new FakeVideoElement({ [VIDEO_SESSION_ATTR]: String(sAutoPause) });
  const rival = new FakeVideoElement({ [VIDEO_SESSION_ATTR]: String(sAutoPause) });
  dispatchBind(el1);
  dispatchBind(rival);
  assert.equal(rival.liveListeners, 0, 'rival connected element must not steal mounted session');
  assert.equal(observers.filter((o) => o.active).length, 1);

  el1.currentTime = 4.2;
  el1.isConnected = false;
  observers.at(-1).trigger();
  assert.equal(el1.pauses, 1);
  assert.equal(el1.liveListeners, 0);
  assert.equal(host.playbackState(A, sAutoPause).state, State.Paused);
  assert.equal(host.playbackState(A, sAutoPause).positionMs, 4200n);
  assert.equal(observers.filter((o) => o.active).length, 0, 'MutationObserver disconnects when no elements bound');

  // Background audio keeps playing on detach and resumes position on reattach.
  const bgEl1 = new FakeVideoElement({ [VIDEO_SESSION_ATTR]: String(sBg) });
  dispatchBind(bgEl1);
  bgEl1.currentTime = 8.0;
  bgEl1.isConnected = false;
  observers.at(-1).trigger();
  assert.equal(bgEl1.pauses, 0, 'allowBackgroundAudio must NOT pause on detach');
  assert.equal(host.playbackState(A, sBg).state, State.Playing);

  const bgEl2 = new FakeVideoElement({ [VIDEO_SESSION_ATTR]: String(sBg) });
  dispatchBind(bgEl2);
  assert.equal(bgEl1.pauses, 1, 'old detached element pauses when new element reattaches');
  assert.equal(bgEl1.liveListeners, 0);
  assert.equal(bgEl2.currentTime, 8.0);

  host.dispose();
  assert.equal(bgEl2.liveListeners, 0);
});

test('session-less initial src adopts matching SSR src without reload and populates CSR src', () => {
  const { events } = recorder();
  const host = createVideoHost(events, rt);

  // CSR mount (sid === 0, no SSR src): sets el.src once and skips redundant writes.
  const csrEl = new FakeVideoElement({ [VIDEO_INITIAL_SRC_ATTR]: 'https://cdn.nv.dev/csr.mp4' });
  dispatchBind(csrEl);
  assert.deepEqual(csrEl.srcWrites, ['https://cdn.nv.dev/csr.mp4']);
  dispatchBind(csrEl);
  assert.deepEqual(csrEl.srcWrites, ['https://cdn.nv.dev/csr.mp4'], 'repeat bind must not rewrite matching src');

  // SSR hydration (sid === 0, matching src): zero reload until initial-src changes.
  const ssrEl = new FakeVideoElement({
    src: 'https://cdn.nv.dev/ssr.mp4',
    [VIDEO_INITIAL_SRC_ATTR]: 'https://cdn.nv.dev/ssr.mp4',
  });
  dispatchBind(ssrEl);
  assert.deepEqual(ssrEl.srcWrites, [], 'matching SSR src must not reload');

  ssrEl.setAttribute(VIDEO_INITIAL_SRC_ATTR, 'https://cdn.nv.dev/next.mp4');
  dispatchBind(ssrEl);
  assert.deepEqual(ssrEl.srcWrites, ['https://cdn.nv.dev/next.mp4']);

  // Unsafe schemes are rejected and clear previously written src with load().
  ssrEl.setAttribute(VIDEO_INITIAL_SRC_ATTR, 'javascript:alert(1)');
  dispatchBind(ssrEl);
  assert.deepEqual(ssrEl.srcWrites, ['https://cdn.nv.dev/next.mp4']);
  assert.equal(ssrEl.getAttribute('src'), null, 'invalidating initial_src must clear stale src');
  assert.equal(ssrEl.loads, 1, 'clearing stale video src must invoke load()');

  // Closing a bound session and reverting to sid=0 with no initial_src clears stale src.
  const sid = host.createSession(A, cfg({ sourceUri: 'https://cdn.nv.dev/live.mp4' }));
  csrEl.removeAttribute(VIDEO_INITIAL_SRC_ATTR);
  csrEl.setAttribute(VIDEO_SESSION_ATTR, String(sid));
  dispatchBind(csrEl);
  assert.equal(csrEl.getAttribute('src'), 'https://cdn.nv.dev/live.mp4');
  host.closeSession(A, sid);
  csrEl.removeAttribute(VIDEO_SESSION_ATTR);
  const loadsBefore = csrEl.loads;
  dispatchBind(csrEl);
  assert.equal(csrEl.getAttribute('src'), null, 'closing session without initial_src must clear stale src');
  assert.equal(csrEl.loads, loadsBefore + 1);

  host.dispose();
});

test('disabling allowBackgroundAudio while detached tears down binding and pauses session', () => {
  const { events, log } = recorder();
  const host = createVideoHost(events, rt);
  const sid = host.createSession(A, cfg({ autoplay: true, allowBackgroundAudio: true }));

  const el = new FakeVideoElement({ [VIDEO_SESSION_ATTR]: String(sid) });
  dispatchBind(el);
  el.currentTime = 6.5;
  el.isConnected = false;
  observers.at(-1).trigger();
  assert.equal(el.pauses, 0, 'background audio stays playing while detached');
  assert.equal(host.playbackState(A, sid).state, State.Playing);

  host.setAllowBackgroundAudio(A, sid, false);
  assert.equal(el.pauses, 1, 'disabling allowBackgroundAudio must pause detached element');
  assert.equal(el.liveListeners, 0, 'detached element listeners must be torn down');
  assert.equal(host.playbackState(A, sid).state, State.Paused);
  assert.equal(host.playbackState(A, sid).positionMs, 6500n);
  assert.deepEqual(log.at(-1), ['stateChanged', A, sid, State.Paused]);

  host.dispose();
});
