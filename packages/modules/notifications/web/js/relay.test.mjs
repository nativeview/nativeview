// Hardening of the Service Worker relay and the host's async state: untrusted worker payloads,
// click handoff targeting, the foreground policy in the worker (badge, persistence across
// restarts, controller changes), push state races, in-flight show races, and push / worker
// helpers (run by `nativeview-codegen`'s `web_host_js_typecheck` and `node --test`).
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';

import {
  capturingEvents,
  cleanup,
  eventRecord,
  fakeCaches,
  hasCode,
  installBroadcastHub,
  installServiceWorker,
  installStubNotification,
  loadServiceWorker,
  makeHost,
  pushData,
  rt,
  sampleReq,
  setGlobal,
  settle,
} from './fixtures.mjs';
import { bytesToBase64Url, whenActive } from './push.js';
import { CHANNEL, eventRecordOf } from './sw_bridge.js';

afterEach(cleanup);

const VAPID = bytesToBase64Url(Uint8Array.from({ length: 65 }, (_, i) => (i === 0 ? 4 : i)).buffer);
const pushConfig = { vapidPublicKey: VAPID, serviceWorkerPath: null, requestProvisional: false };
const live = (env) => env.notifications.filter((n) => !n.closed);

async function connected({ sw = {}, worker = {} } = {}) {
  installBroadcastHub();
  installStubNotification('granted', { maxActions: 2 });
  const env = installServiceWorker(sw);
  const w = loadServiceWorker(env, worker);
  const pushed = [];
  const host = makeHost(capturingEvents(pushed));
  await settle();
  return { env, worker: w, host, pushed };
}

test('worker payloads: forbidden links, invalid ids, Bidi / control text, and non-https endpoints are filtered', async () => {
  const { env, host, pushed } = await connected();
  const send = (seq, body) => env.pageClient.postMessage({ nv: CHANNEL, boot: 'b', seq, ...body });
  send(1, { type: 'event', record: { kind: 1, id: 'ok', url: 'javascript:alert(1)', actionId: 'bad id', actionIndex: 0 } });
  send(2, { type: 'event', record: { kind: 1, id: 'has space' } });
  send(3, { type: 'event', record: { kind: 1, id: 'zw\u200B' } });
  send(4, { type: 'event', record: { kind: 1, id: 'ok2', url: ' /orders/1' } });
  send(5, { type: 'event', record: { kind: 1, id: 'ok3', url: 'blob:https://evil.test/x' } });
  send(6, { type: 'push', message: { id: 'p', title: 'Pay\u202Eyap\u0085\u0007', body: 'a\u2028b\nc', url: 'data:text/html,x' } });
  send(7, { type: 'subscription', subscription: { endpoint: 'http://push.test/1', p256dh: 'k', auth: 'a' } });
  send(8, { type: 'subscription', subscription: { endpoint: 'https://push.test/1', p256dh: 'bad key', auth: 'a' } });
  await settle();
  assert.deepEqual(pushed.slice(0, 3), [
    ['clicked', eventRecord(1, 'ok')],
    ['clicked', eventRecord(1, 'ok2')],
    ['clicked', eventRecord(1, 'ok3', { url: 'blob:https://evil.test/x' })],
  ]);
  const [, message] = pushed[3];
  assert.equal(message.title, 'Payyap');
  assert.equal(message.body, 'ab\nc');
  assert.equal(message.url, null);
  assert.deepEqual(host.currentPushRegistration(), { transport: 3, token: 'https://push.test/1', webPushP256dh: null, webPushAuth: 'a', sandbox: false });
  assert.equal(pushed.length, 5);
});

test('a click is handed only to the window it landed in; untargeted clicks go to any claimant', async () => {
  const { env, worker } = await connected();
  const other = { id: 'client-2', url: env.pageClient.url, focused: false, visibilityState: 'hidden', postMessage() {}, focus: async () => other };
  env.windowClients.push(other);
  const replies = [];
  const claimFrom = (source) =>
    worker.dispatch('message', { data: { nv: CHANNEL, type: 'claim' }, source: { ...source, postMessage: (m) => replies.push([source.id, m.items.length]) } });

  // The focused page (client-1) gets the click; its message is lost here (no listener yet).
  const n = { tag: 't', data: { nvId: 't' }, close() {} };
  const held = worker.fire('notificationclick', { notification: n, action: '' });
  await claimFrom(other);
  await claimFrom(env.pageClient);
  await Promise.all(held);
  assert.deepEqual(replies, [['client-2', 0], ['client-1', 1]]);

  // No window could be opened: whoever claims first gets it.
  env.windowClients.length = 0;
  env.openWindowResult = null;
  const orphan = worker.fire('notificationclick', { notification: n, action: '' });
  await settle();
  await claimFrom(other);
  await Promise.all(orphan);
  assert.deepEqual(replies.at(-1), ['client-2', 1]);
});

test('acks and claims reach the controller before ready settles (cold launch)', async () => {
  installBroadcastHub();
  installStubNotification('granted');
  const env = installServiceWorker({ active: false });
  env.container.controller = env.workerHandle;
  makeHost(undefined);
  env.pageClient.postMessage({ nv: CHANNEL, boot: 'b', seq: 1, type: 'event', record: { kind: 1, id: 'early' } });
  await settle();
  assert.deepEqual(env.pageMessagesToWorker.map((m) => [m.type, m.seq]), [['ack', 1]]);
});

test('pushes honor updateBadge while visible; the policy persists across worker restarts', async () => {
  const caches = fakeCaches();
  const { env, worker, host } = await connected({ worker: { caches } });
  host.setForegroundPresentation({ showBanner: false, playSound: true, updateBadge: false, addToList: false });
  await settle();
  await worker.dispatch('push', { data: pushData({ id: 'a', title: 'A', badge: 3 }) });
  assert.deepEqual(worker.badge, [], 'visible page with updateBadge off');
  assert.equal(live(env).length, 0);

  // A restarted worker (fresh script run) restores the policy from Cache Storage.
  const restarted = loadServiceWorker(env, { caches });
  await restarted.dispatch('push', { data: pushData({ id: 'b', title: 'B', badge: 4 }) });
  assert.deepEqual(restarted.badge, []);
  assert.equal(live(env).length, 0);

  env.pageClient.visibilityState = 'hidden';
  await restarted.dispatch('push', { data: pushData({ id: 'c', title: 'C', badge: 5 }) });
  assert.deepEqual(restarted.badge, [5]);
  assert.deepEqual(live(env).map((n) => n.tag), ['c']);

  // Without Cache Storage the worker falls back to the default policy.
  const bare = loadServiceWorker(env);
  env.pageClient.visibilityState = 'visible';
  await bare.dispatch('push', { data: pushData({ id: 'd', title: 'D', badge: 6 }) });
  assert.deepEqual(bare.badge, [6]);
});

test('a controller change re-sends the policy and re-claims clicks', async () => {
  const { env, host } = await connected();
  host.setForegroundPresentation({ showBanner: false, playSound: false, updateBadge: true, addToList: true });
  env.pageMessagesToWorker.length = 0;
  env.container.dispatchEvent(new Event('controllerchange'));
  await settle();
  assert.deepEqual(env.pageMessagesToWorker.map((m) => m.type), ['policy', 'claim']);
  assert.equal(env.pageMessagesToWorker[0].policy.showBanner, false);
  host.dispose();
  env.pageMessagesToWorker.length = 0;
  env.container.dispatchEvent(new Event('controllerchange'));
  await settle();
  assert.deepEqual(env.pageMessagesToWorker, []);
});

test('worker push hardening: actions capped / de-duplicated without maxActions, unsafe media dropped', async () => {
  const { env, worker } = await connected({ worker: { maxActions: null } });
  const actions = ['a', 'b', 'a', 'bad id', 'c', 'd', 'e'].map((id) => ({ id, label: id.toUpperCase() }));
  await worker.dispatch('push', { data: pushData({ id: 'p', title: 'T', actions, image: 'javascript:alert(1)', icon: 'http://evil.test/i.png' }) });
  const [n] = live(env);
  assert.deepEqual(n.actions.map((a) => a.action), ['a', 'b', 'c', 'd']);
  assert.equal(n.image, undefined);
  assert.equal(n.icon, undefined);
  await worker.dispatch('push', { data: pushData({ id: 'q', title: 'T', image: 'https://cdn.test/i.png', icon: '/icon.png' }) });
  const q = live(env).find((x) => x.tag === 'q');
  assert.equal(q.image, 'https://cdn.test/i.png');
  assert.equal(q.icon, 'https://app.example.test/icon.png');
  await worker.dispatch('push', { data: pushData({ id: 'bad id', title: 'T' }) });
  assert.ok(live(env).some((x) => x.tag.startsWith('push-')), 'invalid ids fall back to a generated one');
});

test('registerPush: dispose mid-flight cancels; a newer unregister wins over an older register', async () => {
  setGlobal('PushManager', function PushManager() {});
  const { env, host } = await connected();
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  const subscribe = env.registration.pushManager.subscribe.bind(env.registration.pushManager);
  env.registration.pushManager.subscribe = async (o) => {
    await gate;
    return subscribe(o);
  };
  const pending = host.registerPush(pushConfig);
  await settle();
  await host.unregisterPush();
  release();
  const reg = await pending;
  assert.equal(reg.token, 'https://push.example.test/send/1', 'the call still reports what it obtained');
  assert.equal(host.currentPushRegistration(), null, 'but the newer unregister owns the cached state');

  const again = host.registerPush(pushConfig);
  host.dispose();
  await assert.rejects(() => again, hasCode(rt.Cancelled));
});

test('a stale startup restore never overwrites a newer registration', async () => {
  setGlobal('PushManager', function PushManager() {});
  installBroadcastHub();
  installStubNotification('granted');
  const env = installServiceWorker();
  await env.registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: new Uint8Array(65) });
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  const getSubscription = env.registration.pushManager.getSubscription.bind(env.registration.pushManager);
  let calls = 0;
  env.registration.pushManager.getSubscription = async () => {
    calls += 1;
    const sub = await getSubscription();
    if (calls === 1) await gate;
    return sub;
  };
  loadServiceWorker(env);
  const host = makeHost(undefined);
  await settle();
  const fresh = await host.registerPush(pushConfig);
  release();
  await settle();
  assert.equal(host.currentPushRegistration().token, fresh.token);
  assert.notEqual(fresh.token, 'https://push.example.test/send/1');
});

test('cancel or replace while showNotification is in flight never leaves a cancelled notification up', async () => {
  const { env, host } = await connected();
  const gates = [];
  const show = env.registration.showNotification.bind(env.registration);
  env.registration.showNotification = (...args) => new Promise((resolve) => gates.push(() => resolve(show(...args))));

  host.scheduleOrShow(sampleReq('x'));
  host.cancelNotification('x');
  gates.shift()();
  await settle();
  assert.deepEqual(live(env), [], 'shown after the cancel, then closed again');
  assert.deepEqual(host.listDelivered(), []);

  host.scheduleOrShow(sampleReq('y', { title: 'first' }));
  host.scheduleOrShow(sampleReq('y', { title: 'second' }));
  gates.shift()();
  await settle();
  gates.shift()();
  await settle();
  assert.deepEqual(live(env).map((n) => n.title), ['second']);
  assert.deepEqual(host.listDelivered(), ['y']);
});

test('Android path: a cancel before ready settles wins; cancel before adopt still closes worker notifications', async () => {
  installBroadcastHub();
  installStubNotification('granted', { throwOnConstruct: true });
  const env = installServiceWorker({ active: false });
  env.container.controller = env.workerHandle;
  const host = makeHost(undefined);
  host.scheduleOrShow(sampleReq('a'));
  host.cancelNotification('a');
  env.activate();
  await settle();
  assert.deepEqual(live(env), []);

  // A worker notification from an earlier page, cancelled before this host adopted the registration.
  installBroadcastHub();
  const env2 = installServiceWorker();
  env2.hasRegistration = true;
  await env2.registration.showNotification('old', { tag: 'old', data: { nvId: 'old' } });
  const host2 = makeHost(undefined);
  host2.cancelNotification('old');
  await settle();
  assert.deepEqual(live(env2), []);
});

test('listDelivered skips foreign notifications without an id', async () => {
  const { env, host } = await connected();
  await env.registration.showNotification('foreign', { tag: '' });
  await env.registration.showNotification('mine', { tag: 'm', data: { nvId: 'm' } });
  host.listDelivered();
  await settle();
  assert.deepEqual(host.listDelivered(), ['m']);
});

test('whenActive settles for workers that activated or died before it listened', async () => {
  const worker = (state) => ({ state, addEventListener() {}, removeEventListener() {} });
  const reg = (w) => ({ active: null, installing: w, waiting: null });
  const r1 = reg(worker('activated'));
  assert.equal(await whenActive(/** @type {any} */ (r1)), r1);
  await assert.rejects(() => whenActive(/** @type {any} */ (reg(worker('redundant')))), /redundant/);
  await assert.rejects(() => whenActive(/** @type {any} */ ({ active: null, installing: null, waiting: null })), /no installing worker/);
});

test('worker event records normalize `foreground` per kind', () => {
  const base = { id: 'n-1', url: '/chat/1', data: [], isRemote: false };
  const fg = (raw) => eventRecordOf({ ...base, ...raw })?.foreground;
  // Body clicks always open the app, even when the worker omitted or cleared the flag.
  assert.equal(fg({ kind: 1 }), true);
  assert.equal(fg({ kind: 1, foreground: false }), true);
  // Actions and replies follow the delivered action's flag.
  assert.equal(fg({ kind: 1, actionId: 'open', actionIndex: 0, foreground: true }), true);
  assert.equal(fg({ kind: 1, actionId: 'archive', actionIndex: 1, foreground: false }), false);
  assert.equal(fg({ kind: 3, actionId: 'reply', actionIndex: 2, replyText: 'ok', foreground: false }), false);
  assert.equal(fg({ kind: 3, actionId: 'reply', actionIndex: 2, replyText: 'ok', foreground: true }), true);
  // An older cached worker omits the flag: actions and replies default to foreground.
  assert.equal(fg({ kind: 1, actionId: 'open', actionIndex: 0 }), true);
  assert.equal(fg({ kind: 1, actionId: 'open', actionIndex: 0, foreground: undefined }), true);
  assert.equal(fg({ kind: 3, actionId: 'reply', actionIndex: 2, replyText: 'ok' }), true);
  // Present but not a literal `true` is background; dismissals never are foreground.
  assert.equal(fg({ kind: 1, actionId: 'open', actionIndex: 0, foreground: 1 }), false);
  assert.equal(fg({ kind: 1, actionId: 'open', actionIndex: 0, foreground: 'true' }), false);
  assert.equal(fg({ kind: 1, actionId: 'open', actionIndex: 0, foreground: null }), false);
  assert.equal(fg({ kind: 2, foreground: true }), false);
  assert.equal(fg({ kind: 2 }), false);
});
