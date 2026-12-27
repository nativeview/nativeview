// Behaviour of `host.js` with an active Service Worker: `showNotification` delivery, the
// `service-worker.js` <-> `sw_bridge.js` protocol (clicks, actions, dismissals, pushes,
// subscription rotation, cold-launch handoff, de-duplication), and Web Push registration
// (run by `nativeview-codegen`'s `web_host_js_typecheck` and `node --test`).
import assert from 'node:assert/strict';
import { afterEach, mock, test } from 'node:test';

import {
  action,
  capturingEvents,
  cleanup,
  eventRecord,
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
import { registerNotificationsServiceWorker } from './host.js';
import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';
import { base64UrlToBytes, bytesToBase64Url, decodeVapidKey } from './push.js';
import { CHANNEL } from './sw_bridge.js';

afterEach(() => {
  mock.timers.reset();
  cleanup();
});

/** Moves `Date.now()` past the host's post-show quiet window so `listDelivered()` re-reads. */
let clockOffset = 0;
function pastQuietWindow() {
  clockOffset += 10_000;
  mock.timers.reset();
  mock.timers.enable({ apis: ['Date'], now: Date.now() + clockOffset });
}

/** A valid VAPID key: `0x04 || 64 bytes`. */
const VAPID_BYTES = Uint8Array.from({ length: 65 }, (_, i) => (i === 0 ? 4 : (i * 37) & 0xff));
const VAPID = bytesToBase64Url(VAPID_BYTES.buffer);
const pushConfig = (overrides = {}) => ({ vapidPublicKey: VAPID, serviceWorkerPath: null, requestProvisional: false, ...overrides });

/** Page + worker + host wired together, the worker already active and adopted. */
async function connected({ permission = 'granted', maxActions = 2, sw = {}, events } = {}) {
  const hub = installBroadcastHub();
  const notif = installStubNotification(permission, { maxActions });
  const env = installServiceWorker(sw);
  const worker = loadServiceWorker(env, { maxActions });
  const pushed = [];
  const host = makeHost(events ?? capturingEvents(pushed));
  await settle();
  return { hub, notif, env, worker, host, pushed };
}

const visibleNotifications = (env) => env.notifications.filter((n) => !n.closed);

test('an active worker delivers through showNotification with actions, image, and relay data', async () => {
  setGlobal('PushManager', function PushManager() {});
  const { env, host, notif, pushed } = await connected();
  assert.equal(env.container.started, 1, 'startMessages() releases queued cold-launch messages');
  assert.deepEqual(env.pageMessagesToWorker.map((m) => m.type), ['policy', 'claim']);

  const data = [{ key: 'order', value: '42' }];
  host.scheduleOrShow(sampleReq('order-42', {
    url: '/orders/42',
    silent: true,
    data,
    actions: [action('open', 'Open'), action('archive', 'Archive', { foreground: false }), action('later', 'Later')],
    attachments: [{ uri: 'https://cdn.example.test/p.png', kind: 0, mimeType: null }],
  }));
  assert.equal(notif.created.length, 0, 'no in-page Notification when a worker is active');
  await settle();
  const [shown] = visibleNotifications(env);
  assert.equal(shown.title, 'Build done');
  assert.equal(shown.body, 'CI\nAll tests passed');
  assert.equal(shown.tag, 'order-42');
  assert.equal(shown.silent, true);
  assert.equal(shown.image, 'https://cdn.example.test/p.png');
  assert.deepEqual(shown.actions, [{ action: 'open', title: 'Open' }, { action: 'archive', title: 'Archive' }]);
  assert.deepEqual(shown.data, { nvId: 'order-42', nvUrl: '/orders/42', nvData: data, nvActions: ['open', 'archive', 'later'], nvBackground: ['archive'], nvTextActions: [] });
  assert.deepEqual(host.listDelivered(), ['order-42']);

  const caps = host.capabilities();
  assert.equal(caps.supportsActionButtons, true);
  assert.equal(caps.maxActions, 2, 'capped by Notification.maxActions');
  assert.equal(caps.supportsAttachments, true);
  assert.equal(caps.maxAttachments, 1);
  assert.equal(caps.supportsRemotePush, true);
  assert.equal(caps.pushTransport, 3);
  assert.deepEqual(pushed, []);
});

test('cancel, cancelAll, replacement, and failed shows keep delivered ids in sync without dismissals', async () => {
  const { env, host, pushed } = await connected();
  host.scheduleOrShow(sampleReq('a'));
  host.scheduleOrShow(sampleReq('b'));
  host.scheduleOrShow(sampleReq('c'));
  host.scheduleOrShow(sampleReq('a', { title: 'A2' }));
  await settle();
  assert.deepEqual(visibleNotifications(env).map((n) => [n.tag, n.title]), [['b', 'Build done'], ['c', 'Build done'], ['a', 'A2']]);

  host.cancelNotification('b');
  await settle();
  assert.deepEqual(visibleNotifications(env).map((n) => n.tag), ['c', 'a']);
  assert.deepEqual(host.listDelivered().sort(), ['a', 'c']);

  // A notification closed outside the host (OS tray, another tab) drops out on the next sync.
  env.notifications.find((n) => n.tag === 'c').closed = true;
  assert.deepEqual(host.listDelivered().sort(), ['a', 'c'], 'no read right after a show');
  await settle();
  assert.deepEqual(host.listDelivered().sort(), ['a', 'c']);
  pastQuietWindow();
  host.listDelivered();
  await settle();
  assert.deepEqual(host.listDelivered(), ['a']);

  host.cancelAll();
  await settle();
  assert.deepEqual(visibleNotifications(env), []);
  assert.deepEqual(host.listDelivered(), []);

  env.showError = new TypeError('No notification permission has been granted for this origin.');
  host.scheduleOrShow(sampleReq('fails'));
  assert.deepEqual(host.listDelivered(), ['fails']);
  await settle();
  assert.deepEqual(host.listDelivered(), []);
  assert.deepEqual(pushed, []);
});

test('getNotifications() is never read while a show is in flight or settling (Chromium drops undisplayed records)', async () => {
  const { env, host, worker } = await connected();
  let reads = 0;
  const original = env.registration.getNotifications;
  env.registration.getNotifications = (filter) => {
    reads += 1;
    return original.call(env.registration, filter);
  };
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  const show = env.registration.showNotification;
  env.registration.showNotification = async (...args) => {
    await gate;
    return show.apply(env.registration, args);
  };
  host.scheduleOrShow(sampleReq('slow'));
  assert.deepEqual(host.listDelivered(), ['slow']);
  release();
  await settle();
  assert.deepEqual(host.listDelivered(), ['slow']);
  assert.equal(reads, 0);

  // A relayed push opens the same window: the worker shows it right after relaying.
  pastQuietWindow();
  host.listDelivered();
  assert.equal(reads, 1);
  await worker.dispatch('push', { data: pushData({ id: 'incoming', title: 'Hi' }) });
  await settle();
  host.listDelivered();
  assert.equal(reads, 1);
  pastQuietWindow();
  await settle();
  host.listDelivered();
  await settle();
  assert.equal(reads, 2);
  assert.deepEqual(host.listDelivered().sort(), ['incoming', 'slow']);
});

test('worker clicks reach only the focused window once (BroadcastChannel + postMessage de-duplicated) and are acknowledged', async () => {
  const { env, worker, host, pushed } = await connected();
  host.scheduleOrShow(sampleReq('msg-1', { url: '/inbox/1', data: [{ key: 'k', value: 'v' }], actions: [action('reply', 'Reply'), action('mute', 'Mute', { foreground: false })] }));
  await settle();
  const [shown] = visibleNotifications(env);

  const done = worker.dispatch('notificationclick', { notification: shown, action: 'reply' });
  await done;
  assert.equal(shown.closed, true);
  assert.equal(env.pageClient.focusCalls, 1);
  assert.deepEqual(env.opened, []);
  const record = eventRecord(1, 'msg-1', { actionId: 'reply', actionIndex: 0, url: '/inbox/1', data: [{ key: 'k', value: 'v' }] });
  assert.deepEqual(pushed, [['clicked', record]]);
  assert.deepEqual(host.pollEvents(), [record]);
  assert.ok(env.pageMessagesToWorker.some((m) => m.type === 'ack'), 'click acknowledged so the handoff releases');
  assert.deepEqual(host.listDelivered(), []);

  // A background action (`foreground: false`) neither focuses nor opens a window.
  host.scheduleOrShow(sampleReq('msg-2', { actions: [action('reply', 'Reply'), action('mute', 'Mute', { foreground: false })] }));
  await settle();
  const second = visibleNotifications(env)[0];
  await worker.dispatch('notificationclick', { notification: second, action: 'mute' });
  assert.equal(env.pageClient.focusCalls, 1);
  // A `foreground: false` action reports a background activation (the router stays put).
  assert.deepEqual(host.pollEvents(), [eventRecord(1, 'msg-2', { actionId: 'mute', actionIndex: 1, foreground: false })]);

  // Body click: no action id / index.
  host.scheduleOrShow(sampleReq('msg-3'));
  await settle();
  await worker.dispatch('notificationclick', { notification: visibleNotifications(env)[0], action: '' });
  assert.deepEqual(host.pollEvents(), [eventRecord(1, 'msg-3')]);
});

test('text-input actions become inline reply fields and replies arrive sanitized and capped', async () => {
  const { env, worker, host, pushed } = await connected();
  const reply = action('reply', 'Reply', { kind: 1, inputPlaceholder: 'Say hi', submitLabel: 'Send' });
  host.scheduleOrShow(sampleReq('r-1', { actions: [reply, action('bare', 'Bare', { kind: 1 })] }));
  await settle();
  const [shown] = visibleNotifications(env);
  assert.deepEqual(shown.actions, [
    { action: 'reply', title: 'Reply', type: 'text', placeholder: 'Say hi' },
    { action: 'bare', title: 'Bare', type: 'text' },
  ]);

  // Chromium: `NotificationEvent.reply` carries the typed text; control characters are stripped
  // and the text is cut to the shared cap on a code point boundary.
  const long = `a\u0000bc${'é'.repeat(NvNotificationsPolicy.maxNotificationReplyBytes)}`;
  await worker.dispatch('notificationclick', { notification: shown, action: 'reply', reply: long });
  const [record] = host.pollEvents();
  assert.equal(record.kind, 3);
  assert.equal(record.actionId, 'reply');
  assert.equal(record.actionIndex, 0);
  assert.ok(record.replyText.startsWith('abc'));
  assert.ok(new TextEncoder().encode(record.replyText).length <= NvNotificationsPolicy.maxNotificationReplyBytes);
  assert.ok(!record.replyText.endsWith('�'));
  assert.deepEqual(pushed, [['clicked', record]]);
  // Replies are held in the worker handoff like clicks, so the page acknowledges them too.
  const acks = env.pageMessagesToWorker.filter((m) => m.type === 'ack');
  assert.equal(acks.length, 1, 'reply acknowledged so the handoff releases');

  // Reply detection reads the page's `nvTextActions`, not only the browser's echo of `type: 'text'`.
  host.scheduleOrShow(sampleReq('r-0', { actions: [reply, action('open', 'Open')] }));
  await settle();
  const echoless = visibleNotifications(env)[0];
  assert.deepEqual(echoless.data.nvTextActions, ['reply']);
  echoless.actions = echoless.actions.map(({ action: id, title }) => ({ action: id, title }));
  await worker.dispatch('notificationclick', { notification: echoless, action: 'reply', reply: 'hi' });
  assert.deepEqual(host.pollEvents(), [eventRecord(3, 'r-0', { actionId: 'reply', actionIndex: 0, replyText: 'hi' })]);

  // An empty submission stays a reply; a body click (no action) never is, even with `reply` set.
  host.scheduleOrShow(sampleReq('r-2', { actions: [reply] }));
  await settle();
  await worker.dispatch('notificationclick', { notification: visibleNotifications(env)[0], action: 'reply', reply: '' });
  assert.deepEqual(host.pollEvents(), [eventRecord(3, 'r-2', { actionId: 'reply', actionIndex: 0, replyText: '' })]);
  host.scheduleOrShow(sampleReq('r-3', { actions: [reply] }));
  await settle();
  await worker.dispatch('notificationclick', { notification: visibleNotifications(env)[0], action: '', reply: 'x' });
  assert.deepEqual(host.pollEvents(), [eventRecord(1, 'r-3')]);
  // Chromium reports `reply: ''` on button clicks too: a button action stays a click.
  host.scheduleOrShow(sampleReq('r-4', { actions: [action('open', 'Open')] }));
  await settle();
  await worker.dispatch('notificationclick', { notification: visibleNotifications(env)[0], action: 'open', reply: '' });
  assert.deepEqual(host.pollEvents(), [eventRecord(1, 'r-4', { actionId: 'open', actionIndex: 0 })]);
});

test('dismissals broadcast on both channels arrive exactly once', async () => {
  const { env, worker, host, pushed } = await connected();
  host.scheduleOrShow(sampleReq('d-1'));
  await settle();
  const [shown] = visibleNotifications(env);
  await worker.dispatch('notificationclose', { notification: shown });
  await settle();
  assert.deepEqual(pushed, [['dismissed', 'd-1']]);
  assert.deepEqual(host.pollEvents(), [eventRecord(2, 'd-1')]);
  assert.deepEqual(host.listDelivered(), []);
});

test('cold launch: a click with no open window opens url and is handed to the host that attaches later', async () => {
  const hub = installBroadcastHub();
  installStubNotification('granted', { maxActions: 2 });
  const env = installServiceWorker({ active: false, controller: false });
  env.windowClients = [];
  const worker = loadServiceWorker(env);
  env.registration.active = env.workerHandle;
  const notification = { tag: 'n-1', data: { nvId: 'n-1', nvUrl: '/orders/7?x=1', nvData: [], nvActions: [], nvRemote: true }, close() {} };
  const held = Promise.all(worker.fire('notificationclick', { notification, action: '' }));
  await settle();
  assert.deepEqual(env.opened, ['https://app.example.test/orders/7?x=1']);

  // The tab boots, its host adopts the registration and claims the click exactly once even though
  // the worker also posted it to the new client before anything listened.
  const pushed = [];
  makeHost(capturingEvents(pushed));
  env.activate();
  await settle();
  await held;
  assert.deepEqual(pushed, [['clicked', eventRecord(1, 'n-1', { url: '/orders/7?x=1', isRemote: true })]]);
  assert.equal(hub.open.size, 2);

  // Foreign-origin deep links and custom schemes open the worker scope instead.
  // Foreign origins, custom schemes, and `blob:` URLs (which can carry another origin) open the scope.
  for (const url of ['https://evil.example/phish', 'myapp://orders/7', 'blob:https://app.example.test/0b7c', 'data:text/html,x']) {
    env.opened.length = 0;
    env.windowClients = [];
    const n = { tag: 'x', data: { nvId: 'x', nvUrl: url }, close() {} };
    worker.fire('notificationclick', { notification: n, action: '' });
    await settle();
    assert.deepEqual(env.opened, ['https://app.example.test/'], url);
  }
});

test('push payloads relay to the page, show remote notifications, and honor the foreground policy', async () => {
  const { env, worker, host, pushed } = await connected();
  await worker.dispatch('push', {
    data: pushData({
      id: 'p-1',
      title: 'New message',
      body: 'Hi',
      url: '/chat/9',
      data: { thread: '9', count: 3 },
      actions: [{ id: 'reply', label: 'Reply' }, { action: 'like', title: 'Like' }, { id: 'x' }],
      image: 'https://cdn.example.test/i.png',
      badge: 4,
    }),
  });
  await settle();
  const message = {
    id: 'p-1',
    title: 'New message',
    body: 'Hi',
    url: '/chat/9',
    silent: false,
    data: [{ key: 'thread', value: '9' }, { key: 'count', value: '3' }],
  };
  assert.equal(pushed.length, 1);
  assert.equal(pushed[0][0], 'pushReceived');
  const { receivedUnixMs, ...rest } = pushed[0][1];
  assert.deepEqual(rest, message);
  assert.equal(typeof receivedUnixMs, 'bigint');
  assert.deepEqual(host.pollPushMessages().map((m) => m.id), ['p-1']);
  assert.deepEqual(host.pollPushMessages(), []);
  assert.deepEqual(worker.badge, [4]);
  const [shown] = visibleNotifications(env);
  assert.equal(shown.title, 'New message');
  assert.deepEqual(shown.actions, [{ action: 'reply', title: 'Reply' }, { action: 'like', title: 'Like' }]);
  assert.equal(shown.data.nvRemote, true);
  assert.equal(shown.image, 'https://cdn.example.test/i.png');

  // Tapping a remote notification reports `isRemote`.
  await worker.dispatch('notificationclick', { notification: shown, action: 'like' });
  assert.deepEqual(host.pollEvents(), [eventRecord(1, 'p-1', { actionId: 'like', actionIndex: 1, url: '/chat/9', data: message.data, isRemote: true })]);

  // Data-only pushes (silent, or no title, or plain text) relay without showing anything.
  await worker.dispatch('push', { data: pushData({ id: 'p-2', silent: true, title: 'quiet' }) });
  await worker.dispatch('push', { data: pushData('plain text body') });
  await worker.dispatch('push', { data: null });
  await settle();
  const relayed = host.pollPushMessages();
  assert.deepEqual(relayed.map((m) => [m.silent, m.body]), [[true, null], [true, 'plain text body'], [true, null]]);
  assert.ok(relayed[1].id.startsWith('push-'));
  assert.equal(visibleNotifications(env).length, 0);

  // A policy hiding foreground banners reaches the worker and suppresses pushes while a focused
  // window is visible.
  host.setForegroundPresentation({ showBanner: false, playSound: true, updateBadge: true, addToList: false });
  await settle();
  await worker.dispatch('push', { data: pushData({ id: 'p-3', title: 'Hidden' }) });
  assert.equal(visibleNotifications(env).length, 0);
  env.pageClient.visibilityState = 'hidden';
  env.pageClient.focused = false;
  await worker.dispatch('push', { data: pushData({ id: 'p-4', title: 'Shown' }) });
  assert.deepEqual(visibleNotifications(env).map((n) => n.tag), ['p-4']);
});

test('the page bridge ignores foreign traffic and bounds hostile worker payloads', async () => {
  const { env, host, pushed } = await connected();
  const send = (msg) => env.pageClient.postMessage(msg);
  send({ type: 'event', record: { kind: 1, id: 'foreign' } });
  send({ nv: 'other', boot: 'b', seq: 1, type: 'event', record: { kind: 1, id: 'x' } });
  send({ nv: CHANNEL, boot: 'b', seq: 'one', type: 'event', record: { kind: 1, id: 'x' } });
  send({ nv: CHANNEL, boot: 'b', seq: 2, type: 'event', record: { kind: 3, id: 'x' } });
  send({ nv: CHANNEL, boot: 'b', seq: 3, type: 'event', record: { kind: 1, id: '' } });
  send({ nv: CHANNEL, boot: 'b', seq: 4, type: 'push', message: { title: 'no id' } });
  send({ nv: CHANNEL, boot: 'b', seq: 5, type: 'subscription', subscription: { endpoint: 42 } });
  await settle();
  assert.deepEqual(pushed, []);

  const P = NvNotificationsPolicy;
  const hugeData = Object.fromEntries(Array.from({ length: P.maxNotificationDataEntries + 4 }, (_, i) => [`k${i}`, 'v'.repeat(P.maxNotificationDataValueBytes + 9)]));
  send({
    nv: CHANNEL,
    boot: 'b',
    seq: 6,
    type: 'push',
    message: { id: 'big', title: '€'.repeat(P.maxNotificationTitleBytes), body: 7, data: hugeData, receivedUnixMs: -5 },
  });
  send({ nv: CHANNEL, boot: 'b', seq: 6, type: 'push', message: { id: 'dup' } });
  send({ nv: CHANNEL, boot: 'b', seq: 7, type: 'event', record: { kind: 1, id: 'e', actionId: 'a', actionIndex: 99 } });
  send({ nv: CHANNEL, boot: 'b', seq: 8, type: 'event', record: { kind: 1, id: 'f', actionId: 'a', foreground: 1 } });
  await settle();
  assert.equal(pushed.length, 3);
  const msg = pushed[0][1];
  assert.equal(msg.id, 'big');
  assert.equal(new TextEncoder().encode(msg.title).length <= P.maxNotificationTitleBytes, true);
  assert.equal(msg.title.endsWith('€'), true, 'truncation never splits a code point');
  assert.equal(msg.body, null);
  assert.equal(msg.data.length, P.maxNotificationDataEntries);
  assert.equal(msg.data[0].value.length, P.maxNotificationDataValueBytes);
  assert.equal(msg.receivedUnixMs > 0n, true);
  // An older worker that omits `foreground` reports an app-opening action; a non-boolean flag is background.
  assert.deepEqual(pushed[1], ['clicked', eventRecord(1, 'e', { actionId: 'a', actionIndex: null })]);
  assert.deepEqual(pushed[2], ['clicked', eventRecord(1, 'f', { actionId: 'a', foreground: false })]);
});

test('dispose closes the BroadcastChannel and detaches listeners; worker notifications stay', async () => {
  const { env, hub, worker, host, pushed } = await connected();
  host.scheduleOrShow(sampleReq('stay'));
  await settle();
  host.dispose();
  assert.equal(hub.open.size, 1, 'only the worker channel remains');
  await worker.dispatch('notificationclose', { notification: visibleNotifications(env)[0] });
  await settle();
  assert.deepEqual(pushed, []);
  assert.equal(visibleNotifications(env).length, 1);
});

test('Android-style pages without new Notification() deliver through the controlling worker', async () => {
  installBroadcastHub();
  installStubNotification('granted', { throwOnConstruct: true });
  const env = installServiceWorker();
  env.hasRegistration = false;
  // `ready` resolves only after the request, so the host has not adopted a registration yet.
  const host = makeHost(undefined);
  host.scheduleOrShow(sampleReq('android'));
  await settle();
  assert.deepEqual(visibleNotifications(env).map((n) => n.tag), ['android']);
  assert.deepEqual(host.listDelivered(), ['android']);
});

test('base64url and VAPID key decoding reject malformed keys', () => {
  assert.deepEqual([...base64UrlToBytes('AQID')], [1, 2, 3]);
  assert.deepEqual([...base64UrlToBytes('_-8')], [255, 239]);
  assert.deepEqual([...base64UrlToBytes('_-8=')], [255, 239]);
  assert.equal(base64UrlToBytes('a+b/'), null);
  assert.equal(base64UrlToBytes('abcde'), null);
  assert.equal(base64UrlToBytes(''), null);
  assert.equal(bytesToBase64Url(new Uint8Array([255, 239, 190]).buffer), '_---');
  assert.equal(bytesToBase64Url(null), null);
  assert.deepEqual(decodeVapidKey(VAPID), VAPID_BYTES);
  assert.equal(decodeVapidKey(` ${VAPID} `), null);
  assert.equal(decodeVapidKey(bytesToBase64Url(VAPID_BYTES.subarray(0, 64).slice().buffer)), null);
  const wrongPrefix = VAPID_BYTES.slice();
  wrongPrefix[0] = 2;
  assert.equal(decodeVapidKey(bytesToBase64Url(wrongPrefix.buffer)), null);
});

test('registerPush subscribes with the VAPID key, maps the subscription, and emits pushTokenChanged once', async () => {
  setGlobal('PushManager', function PushManager() {});
  const { env, host, pushed, notif } = await connected({ permission: 'default' });
  const reg = await host.registerPush(pushConfig());
  assert.equal(notif.StubNotification.permission, 'granted', 'default permission is requested first');
  const [opts] = env.registration.pushManager.calls;
  assert.equal(opts.userVisibleOnly, true);
  assert.deepEqual(new Uint8Array(opts.applicationServerKey), VAPID_BYTES);
  const expected = { transport: 3, token: 'https://push.example.test/send/1', webPushP256dh: 'BPv_PgE', webPushAuth: '-s4B', sandbox: false };
  assert.deepEqual(reg, expected);
  assert.deepEqual(host.currentPushRegistration(), expected);
  assert.deepEqual(pushed, [['pushTokenChanged', expected]]);

  // Same key: the subscription is reused and nothing is re-emitted.
  assert.deepEqual(await host.registerPush(pushConfig()), expected);
  assert.equal(env.registration.pushManager.calls.length, 1);
  assert.equal(pushed.length, 1);

  // A new key replaces the subscription.
  const otherKey = VAPID_BYTES.slice();
  otherKey[5] ^= 0xff;
  const rotated = await host.registerPush(pushConfig({ vapidPublicKey: bytesToBase64Url(otherKey.buffer) }));
  assert.deepEqual(env.registration.pushManager.unsubscribed, ['https://push.example.test/send/1']);
  assert.equal(rotated.token, 'https://push.example.test/send/2');
  assert.deepEqual(pushed.map(([k, r]) => [k, r.token]), [['pushTokenChanged', expected.token], ['pushTokenChanged', rotated.token]]);

  await host.unregisterPush();
  assert.equal(host.currentPushRegistration(), null);
  assert.equal(env.registration.pushManager.current, null);
});

test('registerPush validates input, permission, and maps push-service failures', async () => {
  setGlobal('PushManager', function PushManager() {});
  const { env, host, notif } = await connected();
  for (const key of [null, '', 'not base64!', 'AQID']) {
    await assert.rejects(() => host.registerPush(pushConfig({ vapidPublicKey: key })), hasCode(rt.InvalidArg), String(key));
  }
  env.registration.pushManager.failWith = new DOMException('Registration failed - push service error', 'AbortError');
  await assert.rejects(() => host.registerPush(pushConfig()), hasCode(rt.IoError));
  env.registration.pushManager.failWith = new DOMException('Registration failed - permission denied', 'NotAllowedError');
  await assert.rejects(() => host.registerPush(pushConfig()), hasCode(rt.PermissionDenied));
  notif.StubNotification.permission = 'denied';
  await assert.rejects(() => host.registerPush(pushConfig()), hasCode(rt.PermissionDenied));
  assert.equal(host.currentPushRegistration(), null);
});

test('registerPush registers serviceWorkerPath (or the default drop-in) and waits for activation', async () => {
  setGlobal('PushManager', function PushManager() {});
  installBroadcastHub();
  installStubNotification('granted');
  const env = installServiceWorker({ active: false });
  env.hasRegistration = false;
  const host = makeHost(undefined);
  const reg = await host.registerPush(pushConfig());
  assert.deepEqual(env.registered, ['/nv-notifications-sw.js']);
  assert.equal(reg.transport, 3);
  assert.equal(host.capabilities().supportsActionButtons, true, 'the activated worker is adopted');

  const env2 = installServiceWorker({ active: false });
  env2.hasRegistration = false;
  const host2 = makeHost(undefined);
  await host2.registerPush(pushConfig({ serviceWorkerPath: '/app/sw.js' }));
  assert.deepEqual(env2.registered, ['/app/sw.js']);
});

test('an existing subscription is restored on startup and rotations from the worker re-emit', async () => {
  setGlobal('PushManager', function PushManager() {});
  installBroadcastHub();
  installStubNotification('granted');
  const env = installServiceWorker();
  await env.registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: VAPID_BYTES });
  const worker = loadServiceWorker(env);
  const pushed = [];
  const host = makeHost(capturingEvents(pushed));
  await settle();
  assert.equal(host.currentPushRegistration()?.token, 'https://push.example.test/send/1');
  assert.deepEqual(pushed.map(([k]) => k), ['pushTokenChanged']);

  // `pushsubscriptionchange` without a new subscription re-subscribes with the old key.
  const old = env.registration.pushManager.current;
  env.registration.pushManager.current = null;
  await worker.dispatch('pushsubscriptionchange', { oldSubscription: old, newSubscription: null });
  await settle();
  assert.equal(host.currentPushRegistration()?.token, 'https://push.example.test/send/2');
  assert.deepEqual(new Uint8Array(env.registration.pushManager.calls.at(-1).applicationServerKey), VAPID_BYTES);
  assert.deepEqual(pushed.map(([k, r]) => [k, r.token]), [
    ['pushTokenChanged', 'https://push.example.test/send/1'],
    ['pushTokenChanged', 'https://push.example.test/send/2'],
  ]);

  // A lost subscription (no key to re-subscribe with) clears the cached registration.
  env.registration.pushManager.current = null;
  await worker.dispatch('pushsubscriptionchange', { oldSubscription: null, newSubscription: null });
  await settle();
  assert.equal(host.currentPushRegistration(), null);
});

test('Android first visit without controller delivers once registerNotificationsServiceWorker activates and deduplicates remounts', async () => {
  installBroadcastHub();
  installStubNotification('granted', { throwOnConstruct: true });
  const env = installServiceWorker({ active: false, controller: false });
  env.hasRegistration = false;
  const host = makeHost(undefined);

  // Without any registration or controller, in-page construction failure reports Unsupported honestly.
  assert.throws(() => host.scheduleOrShow(sampleReq('before-sw')), hasCode(rt.Unsupported));

  // Registering starts installation (controller remains null on first visit) and deduplicates repeats.
  const first = registerNotificationsServiceWorker('/nv-notifications-sw.js');
  const second = registerNotificationsServiceWorker('/nv-notifications-sw.js');
  assert.equal(first, second, 'identical in-flight registration is reused');

  // Delivery requested before activation waits for the installing worker instead of throwing.
  host.scheduleOrShow(sampleReq('first-visit'));
  await first;
  await settle();
  assert.deepEqual(env.registered, ['/nv-notifications-sw.js']);
  assert.deepEqual(visibleNotifications(env).map((n) => n.tag), ['first-visit']);
  assert.deepEqual(host.listDelivered(), ['first-visit']);
});

test('registerNotificationsServiceWorker works when called before makeHost (activating before or after)', async () => {
  installBroadcastHub();
  installStubNotification('granted', { throwOnConstruct: true });

  // Case A: registered and activated before host creation.
  const envA = installServiceWorker({ active: false, controller: false });
  envA.hasRegistration = false;
  await registerNotificationsServiceWorker('/nv-notifications-sw.js');
  const hostA = makeHost(undefined);
  hostA.scheduleOrShow(sampleReq('pre-active'));
  await settle();
  assert.deepEqual(visibleNotifications(envA).map((n) => n.tag), ['pre-active']);
  assert.deepEqual(hostA.listDelivered(), ['pre-active']);

  // Case B: registered before host creation, activates after host creation + scheduleOrShow.
  const envB = installServiceWorker({ active: false, controller: false });
  envB.hasRegistration = false;
  const regB = registerNotificationsServiceWorker('/nv-notifications-sw.js');
  const hostB = makeHost(undefined);
  hostB.scheduleOrShow(sampleReq('post-active'));
  await regB;
  await settle();
  assert.deepEqual(visibleNotifications(envB).map((n) => n.tag), ['post-active']);
  assert.deepEqual(hostB.listDelivered(), ['post-active']);
});

test('install failure clears showing/delivered cleanly, surfaces Unsupported afterwards, and allows retry', async () => {
  installBroadcastHub();
  installStubNotification('granted', { throwOnConstruct: true });

  // Failure via registerNotificationsServiceWorker (worker becomes redundant).
  const env = installServiceWorker({ active: false, controller: false });
  env.hasRegistration = false;
  env.failInstall = true;
  const host = makeHost(undefined);
  const failed = registerNotificationsServiceWorker('/nv-notifications-sw.js');
  host.scheduleOrShow(sampleReq('doomed'));
  assert.equal(await failed, null);
  await settle();
  assert.deepEqual(host.listDelivered(), [], 'failed install must clear delivered/showing');
  assert.throws(() => host.scheduleOrShow(sampleReq('after-fail')), hasCode(rt.Unsupported));

  // Retry succeeds once installation works.
  env.failInstall = false;
  const retried = registerNotificationsServiceWorker('/nv-notifications-sw.js');
  host.scheduleOrShow(sampleReq('retry-ok'));
  assert.ok(await retried);
  await settle();
  assert.deepEqual(visibleNotifications(env).map((n) => n.tag), ['retry-ok']);
  assert.deepEqual(host.listDelivered(), ['retry-ok']);

  // Failure via pre-existing installing registration from getRegistration() must not hang on container.ready.
  const env2 = installServiceWorker({ active: false, controller: false });
  const listeners = new Set();
  const installing = {
    state: 'installing',
    scriptURL: 'https://app.example.test/custom-sw.js',
    addEventListener: (_type, fn) => listeners.add(fn),
    removeEventListener: (_type, fn) => listeners.delete(fn),
  };
  env2.registration.installing = installing;
  const host2 = makeHost(undefined);
  await settle();
  host2.scheduleOrShow(sampleReq('pre-existing-fail'));
  installing.state = 'redundant';
  env2.registration.installing = null;
  listeners.forEach((fn) => fn());
  await settle();
  assert.deepEqual(host2.listDelivered(), [], 'redundant pre-existing worker must not wedge delivered');
  assert.throws(() => host2.scheduleOrShow(sampleReq('after-pre-existing-fail')), hasCode(rt.Unsupported));
});

test('registerNotificationsServiceWorker reuses matching scriptURL, replaces non-matching, and drops superseded onActive', async () => {
  installBroadcastHub();
  installStubNotification('granted', { throwOnConstruct: true });

  // Matching existing scriptURL is reused without calling container.register().
  const envMatch = installServiceWorker({ active: true, controller: false, scriptURL: 'https://app.example.test/nv-notifications-sw.js' });
  const hostMatch = makeHost(undefined);
  await registerNotificationsServiceWorker('/nv-notifications-sw.js');
  assert.deepEqual(envMatch.registered, []);
  hostMatch.scheduleOrShow(sampleReq('reused'));
  await settle();
  assert.deepEqual(visibleNotifications(envMatch).map((n) => n.tag), ['reused']);

  // Installing worker on another path does not shadow pendingWorkerFor(container) and triggers register(path).
  const envOther = installServiceWorker({ active: false, controller: false, scriptURL: 'https://app.example.test/other-sw.js' });
  const otherListeners = new Set();
  envOther.registration.installing = {
    state: 'installing',
    scriptURL: 'https://app.example.test/other-sw.js',
    addEventListener: (_type, fn) => otherListeners.add(fn),
    removeEventListener: (_type, fn) => otherListeners.delete(fn),
  };
  const hostOther = makeHost(undefined);
  await settle();
  const regOther = registerNotificationsServiceWorker('/nv-notifications-sw.js');
  hostOther.scheduleOrShow(sampleReq('not-shadowed'));
  await regOther;
  await settle();
  assert.deepEqual(envOther.registered, ['/nv-notifications-sw.js']);
  assert.deepEqual(visibleNotifications(envOther).map((n) => n.tag), ['not-shadowed']);

  // Superseded registration A resolving after B must not overwrite B with stale worker A.
  const envRace = installServiceWorker({ active: false, controller: false });
  envRace.hasRegistration = false;
  const hostRace = makeHost(undefined);
  /** @type {Array<(reg: any) => void>} */
  const resolvers = [];
  envRace.container.register = (path) => {
    envRace.registered.push(path);
    return new Promise((resolve) => resolvers.push(resolve));
  };
  const taskA = registerNotificationsServiceWorker('/sw-a.js');
  const taskB = registerNotificationsServiceWorker('/sw-b.js');
  await settle();
  const regB = { ...envRace.registration, active: { ...envRace.workerHandle, scriptURL: 'https://app.example.test/sw-b.js' } };
  const regA = { ...envRace.registration, active: { ...envRace.workerHandle, scriptURL: 'https://app.example.test/sw-a.js' } };
  resolvers[1](regB);
  await taskB;
  resolvers[0](regA);
  await taskA;
  assert.equal(hostRace.registration, regB, 'stale worker A must not replace newer worker B');
});
