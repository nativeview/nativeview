// Behaviour of `host.js` on Node with a stubbed `globalThis.Notification` (run by
// `nativeview-codegen`'s `web_host_js_typecheck` and `node --test`).
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';

import { createNotificationsHost } from './host.js';
import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';

const rt = Object.freeze({
  Unsupported: -2,
  PermissionDenied: -3,
  InvalidArg: -4,
  IoError: -7,
  fail: (code, message) => Object.assign(new Error(message), { code }),
  fromDomError: (err, fallback) => Object.assign(new Error(String(err)), { code: fallback }),
});

const originalNotification = Object.getOwnPropertyDescriptor(globalThis, 'Notification');

function installStubNotification(initialPermission = 'default', { callbackOnly = false } = {}) {
  const created = [];
  class StubNotification {
    static permission = initialPermission;
    static nextPermission = 'granted';
    static requestPermission(cb) {
      if (callbackOnly) {
        StubNotification.permission = StubNotification.nextPermission;
        if (typeof cb === 'function') cb(StubNotification.permission);
        return undefined;
      }
      return Promise.resolve().then(() => {
        StubNotification.permission = StubNotification.nextPermission;
        return StubNotification.permission;
      });
    }
    constructor(title, options) {
      this.title = title;
      this.options = options;
      this.closed = false;
      this.onclick = null;
      this.onclose = null;
      this.onerror = null;
      created.push(this);
    }
    close() {
      this.closed = true;
      // Match WHATWG Notifications spec: programmatic `close()` dispatches `onclose` if attached.
      this.onclose?.();
    }
  }
  Object.defineProperty(globalThis, 'Notification', {
    value: StubNotification,
    configurable: true,
    writable: true,
  });
  return { StubNotification, created };
}

function sampleReq(id, overrides = {}) {
  return {
    id,
    title: 'Build done',
    body: 'All tests passed',
    subtitle: 'CI',
    tag: 'ci-builds',
    urgency: 1,
    silent: false,
    badge: null,
    url: null,
    channelId: null,
    trigger: null,
    actions: [],
    attachments: [],
    data: [],
    ...overrides,
  };
}

function action(id, label = id) {
  return { id, label, kind: 0, destructive: false, foreground: true, inputPlaceholder: null, submitLabel: null };
}

function eventRecord(kind, id, overrides = {}) {
  return {
    kind,
    id,
    actionId: null,
    actionIndex: null,
    replyText: null,
    url: null,
    data: [],
    isRemote: false,
    ...overrides,
  };
}

function capturingEvents(pushed) {
  return {
    clicked: (event) => pushed.push(['clicked', event]),
    dismissed: (id) => pushed.push(['dismissed', id]),
  };
}

afterEach(() => {
  if (originalNotification) {
    Object.defineProperty(globalThis, 'Notification', originalNotification);
  } else {
    delete globalThis.Notification;
  }
});

test('permission check and Promise-based requestPermission map browser states', async () => {
  const { StubNotification } = installStubNotification('default');
  const host = createNotificationsHost(undefined, rt);
  assert.equal(host.checkPermission(), 0);
  StubNotification.nextPermission = 'granted';
  assert.equal(await host.requestPermission(), 2);
  assert.equal(host.checkPermission(), 2);
  StubNotification.permission = 'denied';
  assert.equal(host.checkPermission(), 1);
});

test('Safari callback-style requestPermission resolves cleanly', async () => {
  const { StubNotification } = installStubNotification('default', { callbackOnly: true });
  const host = createNotificationsHost(undefined, rt);
  StubNotification.nextPermission = 'granted';
  assert.equal(await host.requestPermission(), 2);
  assert.equal(host.checkPermission(), 2);
});

test('missing global Notification reports NotDetermined and throws Unsupported', async () => {
  delete globalThis.Notification;
  const host = createNotificationsHost(undefined, rt);
  assert.equal(host.checkPermission(), 0);
  await assert.rejects(() => host.requestPermission(), (err) => err.code === rt.Unsupported);
  assert.throws(() => host.scheduleOrShow(sampleReq('missing-1')), (err) => err.code === rt.Unsupported);
});

test('denied permission rejects scheduleOrShow with PermissionDenied', () => {
  installStubNotification('denied');
  const host = createNotificationsHost(undefined, rt);
  assert.throws(() => host.scheduleOrShow(sampleReq('denied-1')), (err) => err.code === rt.PermissionDenied);
});

test('scheduleOrShow replaces without spurious dismissed events and binds browser tag to id', () => {
  const { created } = installStubNotification('granted');
  const pushed = [];
  const host = createNotificationsHost(capturingEvents(pushed), rt);

  host.scheduleOrShow(sampleReq('build-1', { silent: true }));
  assert.equal(created.length, 1);
  assert.equal(created[0].title, 'Build done');
  assert.equal(created[0].options.body, 'CI\nAll tests passed');
  assert.equal(created[0].options.tag, 'build-1');
  assert.equal(created[0].options.silent, true);

  // Distinct ID sharing same logical tag gets its own browser tag (`build-2`) and does not clobber `build-1`.
  host.scheduleOrShow(sampleReq('build-2', { tag: 'ci-builds' }));
  assert.equal(created.length, 2);
  assert.equal(created[0].closed, false);
  assert.equal(created[1].options.tag, 'build-2');

  // Replacing with same ID closes prior notification WITHOUT emitting a false `dismissed` event.
  const data = [{ key: 'build', value: '42' }];
  host.scheduleOrShow(sampleReq('build-1', {
    title: 'Build updated',
    body: 'Ready',
    subtitle: null,
    tag: null,
    url: 'app://builds/42',
    data,
  }));
  assert.equal(created[0].closed, true);
  assert.equal(created.length, 3);
  assert.equal(created[2].options.tag, 'build-1');
  assert.deepEqual(pushed, []);
  assert.deepEqual(host.pollEvents(), []);
  assert.deepEqual(host.listDelivered().sort(), ['build-1', 'build-2']);

  // Clicks carry the request's deep link and metadata; dismissals carry neither.
  created[2].onclick();
  created[2].onclose();
  const clicked = eventRecord(1, 'build-1', { url: 'app://builds/42', data });
  assert.deepEqual(pushed, [
    ['clicked', clicked],
    ['dismissed', 'build-1'],
  ]);
  assert.deepEqual(host.pollEvents(), [clicked, eventRecord(2, 'build-1')]);
  assert.deepEqual(host.pollEvents(), []);
  assert.deepEqual(host.listDelivered(), ['build-2']);
});

test('cancelNotification, cancelAll, onerror, and dispose never emit false dismissed events', () => {
  const { created } = installStubNotification('granted');
  const pushed = [];
  const host = createNotificationsHost(capturingEvents(pushed), rt);

  host.scheduleOrShow(sampleReq('c-1'));
  host.scheduleOrShow(sampleReq('c-2'));
  host.scheduleOrShow(sampleReq('c-3'));
  host.scheduleOrShow(sampleReq('c-4'));

  // `onerror` removes notification from active tracking cleanly.
  created[0].onerror();
  host.cancelNotification('c-1');
  assert.equal(created[0].closed, false);

  // `cancelNotification` closes quietly with zero dismissed events.
  host.cancelNotification('c-2');
  assert.equal(created[1].closed, true);
  assert.deepEqual(pushed, []);
  assert.deepEqual(host.pollEvents(), []);

  // `cancelAll` closes remaining active notifications quietly.
  host.cancelAll();
  assert.equal(created[2].closed, true);
  assert.equal(created[3].closed, true);
  assert.deepEqual(pushed, []);
  assert.deepEqual(host.pollEvents(), []);

  // `dispose` closes active notifications, clears queue, and detaches `events`.
  host.scheduleOrShow(sampleReq('d-1'));
  created[4].onclick();
  host.scheduleOrShow(sampleReq('d-2'));
  host.dispose();
  assert.equal(created[5].closed, true);
  assert.deepEqual(host.pollEvents(), []);
  assert.deepEqual(pushed, [['clicked', eventRecord(1, 'd-1')]]);
  assert.deepEqual(host.listDelivered(), []);
});

test('event queue evicts oldest entries at NvNotificationsPolicy.maxNotificationPendingEvents', () => {
  const { created } = installStubNotification('granted');
  const host = createNotificationsHost(undefined, rt);
  const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
  for (let i = 0; i < cap + 5; i += 1) {
    host.scheduleOrShow(sampleReq(`n-${i}`, { title: `Title ${i}`, body: '', subtitle: null, tag: null }));
    created[created.length - 1].onclick();
  }
  const drained = host.pollEvents();
  assert.equal(drained.length, cap);
  assert.equal(drained[0].id, 'n-5');
  assert.equal(drained[cap - 1].id, `n-${cap + 4}`);
});

test('policy bounds for id bytes and actions are enforced', () => {
  installStubNotification('granted');
  const host = createNotificationsHost(undefined, rt);
  const overId = 'a'.repeat(NvNotificationsPolicy.maxNotificationIdBytes + 1);
  assert.throws(() => host.scheduleOrShow(sampleReq(overId)), (err) => err.code === rt.InvalidArg);
  assert.throws(() => host.cancelNotification(overId), (err) => err.code === rt.InvalidArg);

  const maxActions = Array.from({ length: NvNotificationsPolicy.maxNotificationActions }, (_, i) => action(`a-${i}`));
  host.scheduleOrShow(sampleReq('act-max', { actions: maxActions }));
  assert.throws(
    () => host.scheduleOrShow(sampleReq('act-over', { actions: [...maxActions, action('a-extra')] })),
    (err) => err.code === rt.InvalidArg,
  );
  for (const bad of [
    [action('')],
    [action('i'.repeat(NvNotificationsPolicy.maxNotificationActionIdBytes + 1), 'Open')],
    [action('dup', 'One'), action('dup', 'Two')],
    [action('blank', '')],
  ]) {
    assert.throws(
      () => host.scheduleOrShow(sampleReq('act-bad', { actions: bad })),
      (err) => err.code === rt.InvalidArg,
      `expected InvalidArg for ${JSON.stringify(bad.map((a) => [a.id, a.label]))}`,
    );
  }

  assert.throws(
    () => host.scheduleOrShow(sampleReq('title-over', {
      title: 't'.repeat(NvNotificationsPolicy.maxNotificationTitleBytes + 1),
    })),
    (err) => err.code === rt.InvalidArg,
  );
  assert.throws(
    () => host.scheduleOrShow(sampleReq('body-over', {
      body: 'b'.repeat(NvNotificationsPolicy.maxNotificationBodyBytes + 1),
    })),
    (err) => err.code === rt.InvalidArg,
  );
  assert.throws(
    () => host.scheduleOrShow(sampleReq('sub-over', {
      subtitle: 's'.repeat(NvNotificationsPolicy.maxNotificationSubtitleBytes + 1),
    })),
    (err) => err.code === rt.InvalidArg,
  );
  assert.throws(
    () => host.scheduleOrShow(sampleReq('tag-over', {
      tag: 'g'.repeat(NvNotificationsPolicy.maxNotificationTagBytes + 1),
    })),
    (err) => err.code === rt.InvalidArg,
  );
  assert.throws(
    () => host.scheduleOrShow(sampleReq('label-over', {
      actions: [action('long', 'l'.repeat(NvNotificationsPolicy.maxNotificationActionLabelBytes + 1))],
    })),
    (err) => err.code === rt.InvalidArg,
  );
});

test('v2 capabilities and unsupported operations report honestly', async () => {
  installStubNotification('granted');
  const host = createNotificationsHost(undefined, rt);
  const caps = host.capabilities();
  assert.equal(caps.supportsActionButtons, false);
  assert.equal(caps.supportsScheduling, false);
  assert.equal(caps.supportsRemotePush, false);
  assert.equal(caps.maxActions, 0);
  assert.equal(caps.pushTransport, 0);

  const unsupported = (err) => err.code === rt.Unsupported;
  assert.throws(() => host.listPending(), unsupported);
  assert.throws(() => host.upsertChannel({ id: 'c', name: 'C' }), unsupported);
  assert.throws(() => host.deleteChannel('c'), unsupported);
  assert.throws(() => host.setBadgeCount(3), unsupported);
  assert.throws(() => host.setBadgeCount(null), unsupported);
  assert.throws(() => host.setForegroundPresentation({ showBanner: true }), unsupported);
  await assert.rejects(() => host.registerPush({ vapidPublicKey: null }, 1), unsupported);
  await assert.rejects(() => host.unregisterPush(2), unsupported);
  assert.equal(host.currentPushRegistration(), null);
  assert.deepEqual(host.pollPushMessages(), []);
  assert.deepEqual(host.listDelivered(), []);
});
