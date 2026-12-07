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

function installStubNotification(initialPermission = 'default') {
  const created = [];
  class StubNotification {
    static permission = initialPermission;
    static nextPermission = 'granted';
    static async requestPermission() {
      StubNotification.permission = StubNotification.nextPermission;
      return StubNotification.permission;
    }
    constructor(title, options) {
      this.title = title;
      this.options = options;
      this.closed = false;
      this.onclick = null;
      this.onclose = null;
      created.push(this);
    }
    close() {
      this.closed = true;
    }
  }
  Object.defineProperty(globalThis, 'Notification', {
    value: StubNotification,
    configurable: true,
    writable: true,
  });
  return { StubNotification, created };
}

afterEach(() => {
  if (originalNotification) {
    Object.defineProperty(globalThis, 'Notification', originalNotification);
  } else {
    delete globalThis.Notification;
  }
});

test('permission check and requestPermission map browser states', async () => {
  const { StubNotification } = installStubNotification('default');
  const host = createNotificationsHost(undefined, rt);
  assert.equal(host.checkPermission(), 0);
  StubNotification.nextPermission = 'granted';
  assert.equal(await host.requestPermission(), 2);
  assert.equal(host.checkPermission(), 2);
  StubNotification.permission = 'denied';
  assert.equal(host.checkPermission(), 1);
});

test('scheduleOrShow creates, replaces, cancels, and emits click/dismiss events', () => {
  const { created } = installStubNotification('granted');
  const pushed = [];
  const events = {
    clicked: (id, actionIndex) => pushed.push(['clicked', id, actionIndex]),
    dismissed: (id) => pushed.push(['dismissed', id]),
  };
  const host = createNotificationsHost(events, rt);

  host.scheduleOrShow({
    id: 'build-1',
    title: 'Build done',
    body: 'All tests passed',
    subtitle: 'CI',
    tag: 'ci-builds',
    urgency: 1,
    silent: true,
    actionLabels: [],
  });
  assert.equal(created.length, 1);
  assert.equal(created[0].title, 'Build done');
  assert.equal(created[0].options.body, 'CI\nAll tests passed');
  assert.equal(created[0].options.tag, 'ci-builds');
  assert.equal(created[0].options.silent, true);

  // Replacing with same ID closes prior notification.
  host.scheduleOrShow({
    id: 'build-1',
    title: 'Build updated',
    body: 'Ready',
    subtitle: null,
    tag: null,
    urgency: 2,
    silent: false,
    actionLabels: [],
  });
  assert.equal(created[0].closed, true);
  assert.equal(created.length, 2);
  assert.equal(created[1].options.tag, 'build-1');

  created[1].onclick();
  created[1].onclose();
  assert.deepEqual(pushed, [
    ['clicked', 'build-1', null],
    ['dismissed', 'build-1'],
  ]);
  assert.deepEqual(host.pollEvents(), [
    { kind: 1, id: 'build-1', actionIndex: null },
    { kind: 2, id: 'build-1', actionIndex: null },
  ]);
  assert.deepEqual(host.pollEvents(), []);
});

test('event queue evicts oldest entries at NvNotificationsPolicy.maxNotificationPendingEvents', () => {
  const { created } = installStubNotification('granted');
  const host = createNotificationsHost(undefined, rt);
  const cap = NvNotificationsPolicy.maxNotificationPendingEvents;
  for (let i = 0; i < cap + 5; i += 1) {
    host.scheduleOrShow({
      id: `n-${i}`,
      title: `Title ${i}`,
      body: '',
      subtitle: null,
      tag: null,
      urgency: 1,
      silent: false,
      actionLabels: [],
    });
    created[created.length - 1].onclick();
  }
  const drained = host.pollEvents();
  assert.equal(drained.length, cap);
  assert.equal(drained[0].id, 'n-5');
  assert.equal(drained[cap - 1].id, `n-${cap + 4}`);
});
