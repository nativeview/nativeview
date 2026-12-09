// Behaviour of the camera `host.js` on Node with stubbed `navigator.mediaDevices`, tracks and DOM
// targets (run by `nativeview-codegen`'s `web_host_js_typecheck`): surface ownership, events,
// permission refusal, unsupported APIs, cancellation and surface teardown while a request is
// pending, in-place vs. full reconfigure, controls and listener cleanup. Real streams, previews,
// stills and recordings run in `hosts/web-shell/e2e/camera.mjs`.
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';

import { createCameraHost } from './host.js';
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
afterEach(() => { delete globalThis.document; delete globalThis.window; });

const recorder = () => {
  const log = [];
  const events = new Proxy({}, { get: (_t, name) => (...args) => { log.push([name, ...args]); return 0; } });
  return { events, log };
};
const cfg = (over = {}) => ({
  deviceId: '', position: 1, lensKind: 0, formatId: null, constraints: [], enablePhoto: true, enableVideo: true,
  enableAudio: false, enableFrameProcessor: false, targetFps: 30, zoom: 1, torch: 0, stabilization: 0, active: true,
  enableHdr: false, enableMultiCam: false, photoQualityPrioritization: 0, maxPhotoDimensions: null, ...over,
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
