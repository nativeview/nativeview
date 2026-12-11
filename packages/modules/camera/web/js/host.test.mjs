// Behaviour of the camera `host.js` on Node with stubbed `navigator.mediaDevices`, tracks and DOM
// targets (run by `nativeview-codegen`'s `web_host_js_typecheck`): surface ownership, events,
// permission refusal, unsupported APIs, cancellation and surface teardown while a request is
// pending, in-place vs. full reconfigure, controls and listener cleanup. Real streams, previews,
// stills and recordings run in `hosts/web-shell/e2e/camera.mjs`.
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';

import { createCameraHost } from './host.js';
import { takePhoto as captureTakePhoto } from './capture.js';
import { ownedSession } from '../../../../core/host-ts/src/runtime/direct_hybrid.ts';

const S = Object.freeze({ Ok: 0, Unsupported: -2, PermissionDenied: -3, InvalidArg: -4, NotFound: -5, Cancelled: -6, IoError: -7 });
const status = Object.freeze({
  ...S,
  fail: (code, message) => Object.assign(new Error(message), { code }),
  fromDomError: (err, fallback) => {
    const name = err?.name ?? '';
    const code = name === 'NotAllowedError' ? S.PermissionDenied : name === 'NotFoundError' ? S.NotFound : fallback;
    return Object.assign(new Error(name || 'error'), { code });
  },
  ownedSession,
});
const config = Object.freeze({ previewEvent: 'nvcamerapreview', sessionAttr: 'data-nv-camera-session', mirrorAttr: 'data-nv-camera-mirror', mirrorAuto: 'auto' });
const State = { Ready: 1, Active: 2, Interrupted: 3, Closed: 4 };
const A = 10n | (7n << 32n);
const B = 20n | (8n << 32n);

class FakeTrack extends EventTarget {
  constructor(kind, caps = {}) {
    super();
    Object.assign(this, { kind, caps, readyState: 'live', enabled: true, applied: [] });
  }
  stop() { this.readyState = 'ended'; }
  getSettings() { return { width: 1280, height: 720, frameRate: 30, facingMode: 'user', deviceId: 'cam-1' }; }
  getCapabilities() { return this.caps; }
  async applyConstraints(c) { this.applied.push(c); }
}
const stream = (audio) => {
  const tracks = [new FakeTrack('video', { zoom: { min: 1, max: 4 } }), ...(audio ? [new FakeTrack('audio')] : [])];
  return { getTracks: () => tracks, getVideoTracks: () => tracks.filter((t) => t.kind === 'video'), getAudioTracks: () => tracks.filter((t) => t.kind === 'audio') };
};

/** A target counting live listeners. */
class Target extends EventTarget {
  constructor() { super(); this.live = 0; }
  addEventListener(...a) { this.live += 1; super.addEventListener(...a); }
  removeEventListener(...a) { this.live -= 1; super.removeEventListener(...a); }
}

let env;
const gum = { impl: async (c) => stream(c.audio) };
beforeEach(() => {
  const md = new Target();
  md.getUserMedia = (c) => gum.impl(c);
  md.enumerateDevices = async () => [{ kind: 'videoinput', deviceId: 'cam-1', label: 'FaceTime HD Camera' }, { kind: 'audioinput', deviceId: 'mic', label: 'Mic' }];
  const doc = new Target();
  doc.hidden = false;
  doc.querySelectorAll = () => [];
  env = { md, doc, win: new Target() };
  gum.impl = async (c) => stream(c.audio);
  for (const [k, value] of [['navigator', { mediaDevices: md }], ['document', doc], ['window', env.win]]) {
    Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
  }
});
afterEach(() => {
  delete globalThis.document;
  delete globalThis.window;
  delete globalThis.ImageCapture;
  delete globalThis.createImageBitmap;
});

const recorder = () => {
  const log = [];
  const events = new Proxy({}, { get: (_t, name) => (...args) => { log.push([name, ...args]); return 0; } });
  return { events, log };
};
const cfg = (over = {}) => ({
  deviceId: '', position: 1, lensKind: 0, formatId: null, constraints: [], enablePhoto: true, enableVideo: true,
  enableAudio: false, enableFrameProcessor: false, targetFps: 30, zoom: 1, torch: 0, stabilization: 0, active: true,
  enableHdr: false, enableMultiCam: false, photoQualityPrioritization: 0, maxPhotoDimensions: null,
  barcodeScan: { enabled: false, formats: [], throttleMs: 0 }, ...over,
});
const code = async (fn) => {
  try { await fn(); } catch (e) { return e.code; }
  return 0;
};
const tick = () => new Promise((r) => setTimeout(r, 0));

test('open, events, ownership per surface, close', async () => {
  const { events, log } = recorder();
  const host = createCameraHost(events, status, config);
  await tick();
  assert.deepEqual(host.listDevices(A).map((d) => [d.id, d.position]), [['cam-1', 1]], 'videoinputs only, FaceTime -> Front');
  const sid = await host.openSession(A, cfg(), 1);
  assert.deepEqual(log.at(-1), ['sessionStateChanged', A, sid, State.Active]);
  assert.equal(host.capabilities(A).hasCamera, true);
  assert.equal(host.listFormats(A, 'cam-1')[0].formatId, 10, '1280x720 is preset 11, no extra format');
  assert.equal(await code(() => host.listFormats(A, 'nope')), S.NotFound);
  assert.equal(await code(() => host.setActive(B, sid, false)), S.NotFound, 'another surface may not drive it');
  host.setActive(0n, sid, false);
  assert.deepEqual(log.at(-1), ['sessionStateChanged', A, sid, State.Ready]);
  assert.ok(host.sessions.get(sid).stream.getTracks().every((t) => !t.enabled));
  const tracks = host.sessions.get(sid).stream.getTracks();
  host.closeSession(A, sid);
  assert.deepEqual(log.at(-1), ['sessionStateChanged', A, sid, State.Closed]);
  assert.ok(tracks.every((t) => t.readyState === 'ended'));
  assert.equal(await code(() => host.closeSession(A, sid)), S.NotFound);
});

test('refused permission resolves Denied; refused open fails PermissionDenied', async () => {
  const host = createCameraHost(recorder().events, status, config);
  gum.impl = async () => { throw new DOMException('no', 'NotAllowedError'); };
  assert.equal(await host.requestPermission(A, false, 1), 2);
  assert.equal(host.checkPermission(A, false), 2);
  assert.equal(await code(() => host.openSession(A, cfg(), 2)), S.PermissionDenied);
  gum.impl = async () => { throw new DOMException('busy', 'NotReadableError'); };
  assert.equal(await code(() => host.requestPermission(A, false, 3)), S.IoError, 'other errors map to the fallback');
});

test('a missing getUserMedia is Unsupported', async () => {
  globalThis.navigator = {};
  const host = createCameraHost(recorder().events, status, config);
  assert.equal(host.capabilities(A).hasCamera, false);
  assert.equal(await code(() => host.requestPermission(A, false, 1)), S.Unsupported);
  assert.equal(await code(() => host.openSession(A, cfg(), 2)), S.Unsupported);
  assert.equal(await code(() => host.openSession(A, cfg({ formatId: 99 }), 3)), S.NotFound, 'unknown format first');
});

test('cancel and surface teardown while a request is pending stop the late stream', async () => {
  const { events, log } = recorder();
  const host = createCameraHost(events, status, config);
  const late = [];
  gum.impl = () => new Promise((resolve) => late.push(() => { const s = stream(false); resolve(s); return s; }));
  const cancelled = host.openSession(A, cfg(), 7);
  host.cancel(7);
  const s1 = late.shift()();
  assert.equal(await code(() => cancelled), S.Cancelled);
  assert.ok(s1.getTracks().every((t) => t.readyState === 'ended'));

  gum.impl = async (c) => stream(c.audio);
  const keep = await host.openSession(B, cfg(), 8);
  gum.impl = () => new Promise((resolve) => late.push(() => { const s = stream(false); resolve(s); return s; }));
  const torn = host.openSession(A, cfg(), 9);
  host.onSurfaceTeardown(A);
  const s2 = late.shift()();
  assert.equal(await code(() => torn), S.Cancelled);
  assert.ok(s2.getTracks().every((t) => t.readyState === 'ended'));
  assert.equal(host.pending.size, 0);
  assert.ok(host.sessions.has(keep), "the other surface's session survives");
  host.onSurfaceTeardown(B);
  assert.equal(host.sessions.size, 0);
  assert.deepEqual(log.at(-1), ['sessionStateChanged', B, keep, State.Closed]);
});

test('reconfigure applies constraints in place, re-acquires on a device change', async () => {
  const host = createCameraHost(recorder().events, status, config);
  const sid = await host.openSession(A, cfg(), 1);
  const first = host.sessions.get(sid).stream;
  await host.configureSession(A, sid, cfg({ formatId: 12 }), 2);
  assert.equal(host.sessions.get(sid).stream, first, 'same stream');
  assert.deepEqual(first.getVideoTracks()[0].applied.at(-1), { facingMode: { ideal: 'user' }, width: { ideal: 640 }, height: { ideal: 480 }, frameRate: { ideal: 30 } });
  await host.configureSession(A, sid, cfg({ enableAudio: true }), 3);
  assert.notEqual(host.sessions.get(sid).stream, first);
  assert.ok(first.getTracks().every((t) => t.readyState === 'ended'), 'old tracks stop first');
  assert.equal(await code(() => host.configureSession(B, sid, cfg(), 4)), S.NotFound);
});

test('track and page events interrupt the owner', async () => {
  const { events, log } = recorder();
  const host = createCameraHost(events, status, config);
  const sid = await host.openSession(A, cfg(), 1);
  host.sessions.get(sid).videoTrack.dispatchEvent(new Event('ended'));
  assert.deepEqual(log.slice(-2), [['interrupted', A, sid, 4], ['sessionStateChanged', A, sid, State.Interrupted]]);
  host.setActive(A, sid, true);
  env.doc.hidden = true;
  env.doc.dispatchEvent(new Event('visibilitychange'));
  assert.deepEqual(log.slice(-2), [['interrupted', A, sid, 0], ['sessionStateChanged', A, sid, State.Interrupted]]);
  env.win.dispatchEvent(new Event('pagehide'));
  assert.equal(host.sessions.size, 0);
});

test('controls follow the track capabilities', async () => {
  const host = createCameraHost(recorder().events, status, config);
  const sid = await host.openSession(A, cfg(), 1);
  const vt = host.sessions.get(sid).videoTrack;
  host.setZoom(A, sid, 9);
  assert.deepEqual(vt.applied.at(-1), { advanced: [{ zoom: 4 }] }, 'clamped to the track range');
  assert.equal(await code(() => host.setTorch(A, sid, 1)), S.Unsupported);
  assert.equal(await code(() => host.setExposureBias(A, sid, 1)), S.Unsupported);
  assert.equal(await code(() => host.stopRecording(A, sid, 2)), S.InvalidArg, 'not recording');
  assert.equal(await code(() => host.takePhoto(A, sid, { format: 1, quality: 0 }, 3)), S.Unsupported, 'JPEG only');
  assert.equal(await code(() => host.takeSnapshot(A, sid, { format: 0, quality: 85 }, 4)), S.NotFound, 'no decoding preview');
  assert.equal(await code(() => host.setVideoEffectEnabled()), S.Unsupported);
  assert.equal(host.getVideoEffects(A, 0).centerStageSupported, false);
});

test('dispose removes every listener and stops every stream', async () => {
  const host = createCameraHost(recorder().events, status, config);
  const sid = await host.openSession(A, cfg(), 1);
  const tracks = host.sessions.get(sid).stream.getTracks();
  assert.ok(env.md.live > 0 && env.doc.live > 0 && env.win.live > 0);
  host.dispose();
  assert.deepEqual([env.md.live, env.doc.live, env.win.live], [0, 0, 0]);
  assert.ok(tracks.every((t) => t.readyState === 'ended'));
});

function stubCanvasDocument(doc, drawn) {
  doc.createElement = (tag) => {
    assert.equal(tag, 'canvas');
    const canvas = {
      width: 0,
      height: 0,
      getContext: (kind) => (kind === '2d'
        ? { drawImage: (src, x, y, w, h) => drawn.push({ src, x, y, w, h }) }
        : null),
      toBlob: (cb, mime, q) => cb(new Blob([new Uint8Array([0xff, 0xd8, 0xff, 0xd9])], { type: mime }), q),
    };
    return canvas;
  };
}

function makeReadyPreview(sid, width = 1280, height = 720) {
  return {
    isConnected: true,
    readyState: 4,
    videoWidth: width,
    videoHeight: height,
    style: {},
    play: async () => {},
    pause: () => {},
    getAttribute: (name) => (name === config.sessionAttr ? String(sid) : ''),
  };
}

test('takePhoto fast-path grabs live ready preview without calling ImageCapture', async () => {
  const drawn = [];
  stubCanvasDocument(env.doc, drawn);
  let imageCaptureCalls = 0;
  globalThis.ImageCapture = class {
    constructor() { imageCaptureCalls += 1; }
    async takePhoto() { throw new Error('ImageCapture must not be called on fast path'); }
  };

  const host = createCameraHost(recorder().events, status, config);
  const sid = await host.openSession(A, cfg(), 1);
  const preview = makeReadyPreview(sid, 1280, 720);
  host.previews.bound.add(preview);

  const photo = await host.takePhoto(A, sid, { format: 0, flash: 0, quality: 85 }, 2);
  assert.equal(imageCaptureCalls, 0, 'fast path must bypass ImageCapture');
  assert.equal(drawn.length, 1);
  assert.equal(drawn[0].src, preview);
  assert.equal(photo.width, 1280);
  assert.equal(photo.height, 720);
  assert.ok(photo.filePath.startsWith('blob:'));
  host.dispose();
});

test('takePhoto races ImageCapture against timeout and falls back to live preview when stalled', async () => {
  const drawn = [];
  stubCanvasDocument(env.doc, drawn);
  let imageCaptureCalls = 0;
  let receivedSettings = null;
  globalThis.ImageCapture = class {
    constructor() { imageCaptureCalls += 1; }
    async getPhotoCapabilities() {
      return { imageWidth: { min: 640, max: 4032 }, imageHeight: { min: 480, max: 3024 } };
    }
    takePhoto(settings) {
      receivedSettings = settings;
      return new Promise(() => {}); // hangs indefinitely
    }
  };

  const host = createCameraHost(recorder().events, status, config);
  const sid = await host.openSession(A, cfg({ maxPhotoDimensions: { width: 3840, height: 2160 } }), 1);
  const session = host.sessions.get(sid);
  const preview = makeReadyPreview(sid, 1280, 720);

  const start = performance.now();
  const still = await captureTakePhoto(status, session, 90, preview, 0, 40);
  const elapsedMs = performance.now() - start;

  assert.equal(imageCaptureCalls, 1, 'higher-than-preview resolution should attempt ImageCapture');
  assert.deepEqual(receivedSettings, { imageWidth: 3840, imageHeight: 2160 });
  assert.ok(elapsedMs < 500, `timeout fallback should finish promptly (took ${elapsedMs}ms)`);
  assert.equal(drawn.length, 1);
  assert.equal(drawn[0].src, preview);
  assert.equal(still.width, 1280);
  assert.equal(still.height, 720);
  assert.ok(still.blob.size > 0);
  host.dispose();
});

test('takePhoto with explicit flash attempts ImageCapture and falls back to preview on timeout', async () => {
  const drawn = [];
  stubCanvasDocument(env.doc, drawn);
  let receivedSettings = null;
  globalThis.ImageCapture = class {
    takePhoto(settings) {
      receivedSettings = settings;
      return new Promise(() => {}); // hangs indefinitely
    }
  };

  const host = createCameraHost(recorder().events, status, config);
  const sid = await host.openSession(A, cfg(), 1);
  const session = host.sessions.get(sid);
  const preview = makeReadyPreview(sid, 1280, 720);

  const still = await captureTakePhoto(status, session, 90, preview, 1, 40);
  assert.deepEqual(receivedSettings, { fillLightMode: 'flash' });
  assert.equal(drawn.length, 1);
  assert.equal(still.width, 1280);
  assert.equal(still.height, 720);
  host.dispose();
});

test('timed-out getPhotoCapabilities never fires a late takePhoto', async () => {
  const drawn = [];
  stubCanvasDocument(env.doc, drawn);
  let resolveCaps;
  let takePhotoCalls = 0;
  globalThis.ImageCapture = class {
    getPhotoCapabilities() {
      return new Promise((resolve) => { resolveCaps = resolve; });
    }
    async takePhoto() {
      takePhotoCalls += 1;
      return new Blob([new Uint8Array([0xff, 0xd8, 0xff, 0xd9])], { type: 'image/jpeg' });
    }
  };

  const host = createCameraHost(recorder().events, status, config);
  const sid = await host.openSession(A, cfg({ maxPhotoDimensions: { width: 3840, height: 2160 } }), 1);
  const session = host.sessions.get(sid);
  const preview = makeReadyPreview(sid, 1280, 720);

  const still = await captureTakePhoto(status, session, 90, preview, 1, 25);
  assert.equal(still.width, 1280);
  assert.equal(still.height, 720);
  // Resolve getPhotoCapabilities late, after timeout has already fired.
  resolveCaps({ imageWidth: { min: 640, max: 4032 }, imageHeight: { min: 480, max: 3024 }, fillLightMode: ['off', 'auto', 'flash'] });
  await tick();
  await tick();
  assert.equal(takePhotoCalls, 0, 'late getPhotoCapabilities resolution must not fire takePhoto');
  host.dispose();
});

test('timed-out takePhoto(settings) rejection never fires a retry takePhoto', async () => {
  const drawn = [];
  stubCanvasDocument(env.doc, drawn);
  let rejectShot;
  let takePhotoCalls = 0;
  globalThis.ImageCapture = class {
    takePhoto() {
      takePhotoCalls += 1;
      return new Promise((_resolve, reject) => { rejectShot = reject; });
    }
  };

  const host = createCameraHost(recorder().events, status, config);
  const sid = await host.openSession(A, cfg(), 1);
  const session = host.sessions.get(sid);
  const preview = makeReadyPreview(sid, 1280, 720);

  const still = await captureTakePhoto(status, session, 90, preview, 1, 25);
  assert.equal(still.width, 1280);
  assert.equal(still.height, 720);
  assert.equal(takePhotoCalls, 1);
  // Reject first takePhoto(settings) late, after timeout has already fired.
  rejectShot(new DOMException('failed', 'OperationError'));
  await tick();
  await tick();
  assert.equal(takePhotoCalls, 1, 'late rejection after timeout must not retry takePhoto');
  host.dispose();
});

test('takePhoto skips fast path when videoHeight === 0 and falls back to ImageCapture', async () => {
  const drawn = [];
  stubCanvasDocument(env.doc, drawn);
  let takePhotoCalls = 0;
  globalThis.ImageCapture = class {
    async takePhoto() {
      takePhotoCalls += 1;
      return new Blob([new Uint8Array([0xff, 0xd8, 0xff, 0xd9])], { type: 'image/jpeg' });
    }
  };
  const prevCreateImageBitmap = globalThis.createImageBitmap;
  globalThis.createImageBitmap = async () => ({ width: 1280, height: 720, close() {} });
  try {
    const host = createCameraHost(recorder().events, status, config);
    const sid = await host.openSession(A, cfg(), 1);
    const session = host.sessions.get(sid);
    const brokenPreview = makeReadyPreview(sid, 1280, 0);

    const still = await captureTakePhoto(status, session, 90, brokenPreview, 0, 200);
    assert.equal(takePhotoCalls, 1, 'videoHeight === 0 must not use preview fast path');
    assert.equal(drawn.length, 0, 'canvas fast path must be skipped when videoHeight === 0');
    assert.equal(still.width, 1280);
    assert.equal(still.height, 720);
    host.dispose();
  } finally {
    globalThis.createImageBitmap = prevCreateImageBitmap;
  }
});

test('takePhoto falls through to ImageCapture when fast-path drawStill returns null', async () => {
  env.doc.createElement = (tag) => {
    assert.equal(tag, 'canvas');
    return { width: 0, height: 0, getContext: () => null };
  };
  let takePhotoCalls = 0;
  globalThis.ImageCapture = class {
    async takePhoto() {
      takePhotoCalls += 1;
      return new Blob([new Uint8Array([0xff, 0xd8, 0xff, 0xd9])], { type: 'image/jpeg' });
    }
  };
  const prevCreateImageBitmap = globalThis.createImageBitmap;
  globalThis.createImageBitmap = async () => ({ width: 1280, height: 720, close() {} });
  try {
    const host = createCameraHost(recorder().events, status, config);
    const sid = await host.openSession(A, cfg(), 1);
    const session = host.sessions.get(sid);
    const preview = makeReadyPreview(sid, 1280, 720);

    const still = await captureTakePhoto(status, session, 90, preview, 0, 200);
    assert.equal(takePhotoCalls, 1, 'null fast-path drawStill must fall through to ImageCapture');
    assert.equal(still.width, 1280);
    assert.equal(still.height, 720);
    host.dispose();
  } finally {
    globalThis.createImageBitmap = prevCreateImageBitmap;
  }
});

test('takePhoto portrait preview matches landscape maxPhotoDimensions on the fast path', async () => {
  const drawn = [];
  stubCanvasDocument(env.doc, drawn);
  let imageCaptureCalls = 0;
  globalThis.ImageCapture = class {
    constructor() { imageCaptureCalls += 1; }
    async takePhoto() { throw new Error('ImageCapture must not be called for rotated matching portrait preview'); }
  };

  const host = createCameraHost(recorder().events, status, config);
  const sid = await host.openSession(A, cfg({ maxPhotoDimensions: { width: 1280, height: 720 } }), 1);
  const session = host.sessions.get(sid);
  const portraitPreview = makeReadyPreview(sid, 720, 1280);

  const still = await captureTakePhoto(status, session, 90, portraitPreview, 0, 200);
  assert.equal(imageCaptureCalls, 0, 'rotated portrait preview must stay on fast path');
  assert.equal(drawn.length, 1);
  assert.equal(still.width, 405);
  assert.equal(still.height, 720);
  host.dispose();
});

test('takePhoto passes fillLightMode off/flash/auto when ImageCapture reports fillLightMode caps', async () => {
  const drawn = [];
  stubCanvasDocument(env.doc, drawn);
  const received = [];
  globalThis.ImageCapture = class {
    async getPhotoCapabilities() {
      return { fillLightMode: ['off', 'auto', 'flash'] };
    }
    async takePhoto(settings) {
      received.push(settings);
      return new Blob([new Uint8Array([0xff, 0xd8, 0xff, 0xd9])], { type: 'image/jpeg' });
    }
  };
  const prevCreateImageBitmap = globalThis.createImageBitmap;
  globalThis.createImageBitmap = async () => ({ width: 1280, height: 720, close() {} });
  try {
    const host = createCameraHost(recorder().events, status, config);
    const sid = await host.openSession(A, cfg(), 1);
    const session = host.sessions.get(sid);

    await captureTakePhoto(status, session, 90, null, 0, 200);
    await captureTakePhoto(status, session, 90, null, 1, 200);
    await captureTakePhoto(status, session, 90, null, 2, 200);
    assert.deepEqual(received, [
      { fillLightMode: 'off' },
      { fillLightMode: 'flash' },
      { fillLightMode: 'auto' },
    ]);
    host.dispose();
  } finally {
    globalThis.createImageBitmap = prevCreateImageBitmap;
  }
});

test('barcode scanning uses BarcodeDetector, throttles duplicates, and degrades gracefully when absent', async () => {
  // 1. Missing BarcodeDetector is a clean no-op.
  delete globalThis.BarcodeDetector;
  const { events: ev0, log: log0 } = recorder();
  const host0 = createCameraHost(ev0, status, config);
  const sid0 = await host0.openSession(A, cfg({ barcodeScan: { enabled: true, formats: [0], throttleMs: 50 } }), 1);
  await tick();
  assert.equal(log0.filter(([n]) => n === 'barcodeDetected').length, 0);
  host0.dispose();

  // 2. Active BarcodeDetector detects QR codes, normalizes bounds, filters formats, and throttles repeats.
  let detectCalls = 0;
  class FakeBarcodeDetector {
    constructor(opts) { this.opts = opts; }
    async detect() {
      detectCalls += 1;
      return [
        { rawValue: 'nv://pair?host=192.168.1.5&token=abc', format: 'qr_code', boundingBox: { x: 160, y: 120, width: 320, height: 240 } },
        { rawValue: '1234567890128', format: 'ean_13', boundingBox: { x: 0, y: 0, width: 100, height: 50 } },
      ];
    }
  }
  globalThis.BarcodeDetector = FakeBarcodeDetector;
  try {
    const { events, log } = recorder();
    const host = createCameraHost(events, status, config);
    const fakeVideo = { readyState: 4, videoWidth: 640, videoHeight: 480 };
    host.previews.ready = (id) => (id === 1 ? /** @type {any} */ (fakeVideo) : null);

    const sid = await host.openSession(A, cfg({ barcodeScan: { enabled: true, formats: [0], throttleMs: 500 } }), 1);
    await new Promise((r) => setTimeout(r, 80));
    const hits = log.filter(([n]) => n === 'barcodeDetected');
    assert.ok(detectCalls >= 1, 'expected BarcodeDetector.detect to run');
    assert.equal(hits.length, 1, 'duplicate QR within throttle window suppressed and EAN-13 filtered out');
    assert.deepEqual(hits[0], [
      'barcodeDetected',
      A,
      {
        sessionId: sid,
        format: 0,
        value: 'nv://pair?host=192.168.1.5&token=abc',
        x: 0.25,
        y: 0.25,
        width: 0.5,
        height: 0.5,
      },
    ]);
    // Track mute stops scanning; track unmute resumes scanning automatically.
    const vt = host.sessions.get(sid).videoTrack;
    vt.dispatchEvent(new Event('mute'));
    const callsWhileMuted = detectCalls;
    await new Promise((r) => setTimeout(r, 45));
    assert.equal(detectCalls, callsWhileMuted, 'mute must stop barcode polling');
    vt.dispatchEvent(new Event('unmute'));
    await new Promise((r) => setTimeout(r, 45));
    assert.ok(detectCalls > callsWhileMuted, 'unmute must resume barcode polling');

    host.closeSession(A, sid);
    host.dispose();
  } finally {
    delete globalThis.BarcodeDetector;
  }

  // 3. LRU eviction refreshes insertion order when an existing key is re-emitted after throttleMs.
  let round = 0;
  class LruBarcodeDetector {
    async detect() {
      round += 1;
      if (round === 1) {
        return Array.from({ length: 64 }, (_, i) => ({
          rawValue: `code-${i}`,
          format: 'qr_code',
          boundingBox: { x: 0, y: 0, width: 10, height: 10 },
        }));
      }
      if (round === 2) {
        // Refresh code-0 so code-1 becomes oldest, then insert code-64 to evict code-1 (not code-0).
        return [
          { rawValue: 'code-0', format: 'qr_code', boundingBox: { x: 0, y: 0, width: 10, height: 10 } },
          { rawValue: 'code-64', format: 'qr_code', boundingBox: { x: 0, y: 0, width: 10, height: 10 } },
        ];
      }
      // On round 3 (immediately after round 2 within throttleMs): code-0 must still be throttled,
      // while evicted code-1 should emit immediately.
      return [
        { rawValue: 'code-0', format: 'qr_code', boundingBox: { x: 0, y: 0, width: 10, height: 10 } },
        { rawValue: 'code-1', format: 'qr_code', boundingBox: { x: 0, y: 0, width: 10, height: 10 } },
      ];
    }
  }
  globalThis.BarcodeDetector = LruBarcodeDetector;
  try {
    const { events, log } = recorder();
    const host = createCameraHost(events, status, config);
    const fakeVideo = { readyState: 4, videoWidth: 100, videoHeight: 100 };
    host.previews.ready = (id) => (id === 1 ? /** @type {any} */ (fakeVideo) : null);
    const sid = await host.openSession(A, cfg({ barcodeScan: { enabled: true, formats: [0], throttleMs: 25 } }), 1);
    await new Promise((r) => setTimeout(r, 95));
    const vals = log.filter(([n]) => n === 'barcodeDetected').map(([, , b]) => b.value);
    assert.ok(vals.includes('code-64'), 'code-64 should be detected');
    assert.ok(vals.filter((v) => v === 'code-1').length >= 2, 'evicted code-1 should re-emit');
    host.closeSession(A, sid);
    host.dispose();
  } finally {
    delete globalThis.BarcodeDetector;
  }
});
