// Behaviour of `host.js` without a Service Worker (in-page `new Notification(...)` delivery),
// session scheduling, the Badging API, and foreground policy, on Node with stubbed browser
// globals (run by `nativeview-codegen`'s `web_host_js_typecheck` and `node --test`).
import assert from 'node:assert/strict';
import { afterEach, mock, test } from 'node:test';

import {
  action,
  capturingEvents,
  cleanup,
  eventRecord,
  hasCode,
  installStubNotification,
  makeHost,
  rt,
  sampleReq,
  setGlobal,
} from './fixtures.mjs';
import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';
import { MAX_TIMEOUT_MS, firstFireMs, nextCalendarMs, repeatFireMs } from './scheduler.js';

afterEach(() => {
  mock.timers.reset();
  cleanup();
});

test('permission check and Promise-based requestPermission map browser states', async () => {
  const { StubNotification } = installStubNotification('default');
  const host = makeHost(undefined);
  assert.equal(host.checkPermission(), 0);
  StubNotification.nextPermission = 'granted';
  assert.equal(await host.requestPermission(), 2);
  assert.equal(host.checkPermission(), 2);
  StubNotification.permission = 'denied';
  assert.equal(host.checkPermission(), 1);
});

test('Safari callback-style requestPermission resolves cleanly', async () => {
  const { StubNotification } = installStubNotification('default', { callbackOnly: true });
  const host = makeHost(undefined);
  StubNotification.nextPermission = 'granted';
  assert.equal(await host.requestPermission(), 2);
  assert.equal(host.checkPermission(), 2);
});

test('missing global Notification reports NotDetermined and throws Unsupported', async () => {
  setGlobal('Notification', undefined);
  const host = makeHost(undefined);
  assert.equal(host.checkPermission(), 0);
  await assert.rejects(() => host.requestPermission(), (err) => err.code === rt.Unsupported);
  assert.throws(() => host.scheduleOrShow(sampleReq('missing-1')), (err) => err.code === rt.Unsupported);
});

test('denied permission rejects scheduleOrShow with PermissionDenied', () => {
  installStubNotification('denied');
  const host = makeHost(undefined);
  assert.throws(() => host.scheduleOrShow(sampleReq('denied-1')), (err) => err.code === rt.PermissionDenied);
});

test('scheduleOrShow replaces without spurious dismissed events and binds browser tag to id', () => {
  const { created } = installStubNotification('granted');
  const pushed = [];
  const host = makeHost(capturingEvents(pushed));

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
  const host = makeHost(capturingEvents(pushed));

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

  // `cancelAllPackage` behaves identically on Web and closes active notifications quietly.
  host.scheduleOrShow(sampleReq('p-1'));
  host.cancelAllPackage();
  assert.equal(created[4].closed, true);
  assert.deepEqual(host.listDelivered(), []);
  assert.deepEqual(pushed, []);
  assert.deepEqual(host.pollEvents(), []);

  // `dispose` closes active notifications, clears queue, and detaches `events`.
  host.scheduleOrShow(sampleReq('d-1'));
  created[5].onclick();
  host.scheduleOrShow(sampleReq('d-2'));
  host.dispose();
  assert.equal(created[6].closed, true);
  assert.deepEqual(host.pollEvents(), []);
  assert.deepEqual(pushed, [['clicked', eventRecord(1, 'd-1')]]);
  assert.deepEqual(host.listDelivered(), []);
});

test('event queue evicts oldest entries at NvNotificationsPolicy.maxNotificationPendingEvents', () => {
  const { created } = installStubNotification('granted');
  const host = makeHost(undefined);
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
  const host = makeHost(undefined);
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

test('capabilities without a Service Worker and unsupported operations report honestly', async () => {
  installStubNotification('granted');
  const host = makeHost(undefined);
  const caps = host.capabilities();
  assert.equal(caps.supportsActionButtons, false);
  assert.equal(caps.maxActions, 0);
  assert.equal(caps.supportsAttachments, false);
  assert.equal(caps.supportsScheduling, true);
  assert.equal(caps.supportsRepeatingSchedule, true);
  assert.equal(caps.supportsForegroundPolicy, true);
  assert.equal(caps.supportsRemotePush, false);
  assert.equal(caps.supportsSilentPush, false);
  assert.equal(caps.supportsAppBadge, false);
  assert.equal(caps.pushTransport, 0);
  assert.equal(caps.liveSurface, 6);
  assert.equal(caps.supportsLivePromoted, false);
  assert.equal(caps.supportsLiveProgress, true);
  assert.equal(caps.supportsLiveTimer, false);

  const unsupported = hasCode(rt.Unsupported);
  const channel = { id: 'c', name: 'C', description: null, urgency: 1, silent: false, vibration: true, showBadge: true, groupId: null };
  assert.throws(() => host.upsertChannel(channel), unsupported);
  // Malformed channels fail as invalid before the unsupported verdict, like every other host.
  const invalid = hasCode(rt.InvalidArg);
  for (const bad of [
    { ...channel, id: 'has space' },
    { ...channel, name: ' ' },
    { ...channel, name: 'n'.repeat(NvNotificationsPolicy.maxNotificationChannelNameBytes + 1) },
    { ...channel, description: 'd'.repeat(NvNotificationsPolicy.maxNotificationChannelDescBytes + 1) },
    { ...channel, groupId: '' },
  ]) {
    assert.throws(() => host.upsertChannel(bad), invalid);
  }
  assert.throws(() => host.upsertChannel({ ...channel, name: 'n'.repeat(NvNotificationsPolicy.maxNotificationChannelNameBytes) }), unsupported);
  assert.throws(() => host.deleteChannel('c'), unsupported);
  for (const bad of ['', 'has space', 'c'.repeat(NvNotificationsPolicy.maxNotificationChannelIdBytes + 1), 'bidi‮']) {
    assert.throws(() => host.deleteChannel(bad), invalid);
  }
  assert.throws(() => host.deleteChannel('c'.repeat(NvNotificationsPolicy.maxNotificationChannelIdBytes)), unsupported);
  assert.throws(() => host.setBadgeCount(3), unsupported);
  assert.throws(() => host.setBadgeCount(null), unsupported);
  await assert.rejects(() => host.registerPush({ vapidPublicKey: null, serviceWorkerPath: null, requestProvisional: false }), unsupported);
  await host.unregisterPush();
  assert.equal(host.currentPushRegistration(), null);
  assert.deepEqual(host.pollPushMessages(), []);
  assert.deepEqual(host.listDelivered(), []);
  assert.deepEqual(host.listPending(), []);

  setGlobal('Notification', undefined);
  const bare = host.capabilities();
  assert.equal(bare.supportsScheduling, false);
  assert.equal(bare.supportsForegroundPolicy, false);
});

test('in-page delivery maps urgency, https image attachments, and never passes actions to new Notification()', () => {
  const { created } = installStubNotification('granted');
  const host = makeHost(undefined);
  host.scheduleOrShow(sampleReq('rich', {
    urgency: 2,
    actions: [action('open', 'Open')],
    attachments: [
      { uri: 'file:///tmp/a.png', kind: 0, mimeType: null },
      { uri: 'https://cdn.example.test/clip.mp4', kind: 2, mimeType: null },
      { uri: 'https://cdn.example.test/img/cover.png', kind: 0, mimeType: 'image/png' },
    ],
  }));
  const opts = created[0].options;
  assert.equal(opts.requireInteraction, true);
  assert.equal(opts.image, 'https://cdn.example.test/img/cover.png');
  assert.equal(opts.actions, undefined);
  assert.deepEqual(opts.data.nvActions, ['open']);
  host.scheduleOrShow(sampleReq('native-only', { urgency: 0, attachments: [{ uri: 'asset://cover.png', kind: 0, mimeType: null }] }));
  assert.equal(created[1].options.requireInteraction, false);
  assert.equal(created[1].options.image, undefined, 'file:// and asset:// images are native-only');

  // Script, data, blob, plain-http, and relative image URIs never reach the browser.
  for (const uri of ['javascript:alert(1)', 'data:image/png;base64,AAAA', 'blob:https://app.test/u', 'http://cdn.test/a.png', 'img/a.png']) {
    assert.throws(() => host.scheduleOrShow(sampleReq('bad', { attachments: [{ uri, kind: 0, mimeType: null }] })), hasCode(rt.InvalidArg), uri);
  }
  assert.equal(created.length, 2);
});

test('a throwing Notification constructor without a controlling worker surfaces the error', () => {
  installStubNotification('granted', { throwOnConstruct: true });
  const host = makeHost(undefined);
  assert.throws(() => host.scheduleOrShow(sampleReq('x')), hasCode(rt.Unsupported));
  assert.deepEqual(host.listDelivered(), []);
});

test('badge count drives navigator.setAppBadge / clearAppBadge, including request.badge', async () => {
  installStubNotification('granted');
  const calls = [];
  setGlobal('navigator', {
    setAppBadge: async (n) => calls.push(['set', n]),
    clearAppBadge: async () => calls.push(['clear']),
  });
  const host = makeHost(undefined);
  assert.equal(host.capabilities().supportsAppBadge, true);
  host.setBadgeCount(7);
  host.setBadgeCount(0);
  host.setBadgeCount(null);
  host.scheduleOrShow(sampleReq('b', { badge: 3 }));
  host.scheduleOrShow(sampleReq('b0', { badge: 0 }));
  assert.deepEqual(calls, [['set', 7], ['clear'], ['clear'], ['set', 3], ['clear']]);

  // A rejected badge promise (no installed app) never escapes as an unhandled rejection.
  setGlobal('navigator', { setAppBadge: () => Promise.reject(new Error('NotAllowedError')), clearAppBadge: async () => {} });
  host.setBadgeCount(1);
  await new Promise((resolve) => setImmediate(resolve));
});

test('foreground policy applies only while the page is visible', () => {
  const { created } = installStubNotification('granted');
  const calls = [];
  setGlobal('navigator', { setAppBadge: async (n) => calls.push(n), clearAppBadge: async () => calls.push(0) });
  const doc = { visibilityState: 'visible' };
  setGlobal('document', doc);
  const host = makeHost(undefined);

  host.setForegroundPresentation({ showBanner: false, playSound: false, updateBadge: false, addToList: false });
  host.scheduleOrShow(sampleReq('fg-hidden', { badge: 2 }));
  assert.equal(created.length, 0);
  assert.deepEqual(calls, []);
  assert.deepEqual(host.listDelivered(), []);

  // A list-only policy still shows (the web has no list-only delivery) but without sound.
  host.setForegroundPresentation({ showBanner: false, playSound: false, updateBadge: true, addToList: true });
  host.scheduleOrShow(sampleReq('fg-quiet', { badge: 4 }));
  assert.equal(created.length, 1);
  assert.equal(created[0].options.silent, true);
  assert.deepEqual(calls, [4]);

  // In the background the policy does not apply.
  doc.visibilityState = 'hidden';
  host.setForegroundPresentation({ showBanner: false, playSound: false, updateBadge: false, addToList: false });
  host.scheduleOrShow(sampleReq('bg', { badge: 5 }));
  assert.equal(created.length, 2);
  assert.equal(created[1].options.silent, false);
  assert.deepEqual(calls, [4, 5]);
});

const trigger = (kind, overrides = {}) => ({ kind, valueI64: 0n, hour: 0, minute: 0, weekday: 0, repeats: false, exact: false, ...overrides });

test('DelaySeconds schedules fire once, are listed as pending, and cancel cleanly', () => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 1_000_000 });
  const { created } = installStubNotification('granted');
  const host = makeHost(undefined);

  host.scheduleOrShow(sampleReq('later', { trigger: trigger(1, { valueI64: 30n }), channelId: 'alerts' }));
  host.scheduleOrShow(sampleReq('never', { trigger: trigger(1, { valueI64: 10n }) }));
  assert.equal(created.length, 0);
  assert.deepEqual(host.listPending(), [
    { id: 'later', title: 'Build done', channelId: 'alerts', nextFireUnixMs: 1_030_000n, repeats: false },
    { id: 'never', title: 'Build done', channelId: null, nextFireUnixMs: 1_010_000n, repeats: false },
  ]);
  host.cancelNotification('never');
  mock.timers.tick(29_999);
  assert.equal(created.length, 0);
  mock.timers.tick(1);
  assert.equal(created.length, 1);
  assert.equal(created[0].options.tag, 'later');
  assert.deepEqual(host.listPending(), []);
  assert.deepEqual(host.listDelivered(), ['later']);
  mock.timers.tick(60_000);
  assert.equal(created.length, 1);
});

test('repeating DelaySeconds re-arms and skips occurrences missed while suspended', () => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 0 });
  const { created } = installStubNotification('granted');
  const host = makeHost(undefined);
  host.scheduleOrShow(sampleReq('tick', { trigger: trigger(1, { valueI64: 60n, repeats: true }) }));
  mock.timers.tick(60_000);
  mock.timers.tick(60_000);
  assert.equal(created.length, 2);
  assert.deepEqual(host.listPending().map((p) => [p.nextFireUnixMs, p.repeats]), [[180_000n, true]]);
  assert.equal(repeatFireMs(trigger(1, { valueI64: 60n, repeats: true }), 120_000, 400_000), 420_000);
  host.cancelAll();
  mock.timers.tick(600_000);
  assert.equal(created.length, 2);
});

test('an immediate request replaces a pending schedule with the same id', () => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 0 });
  const { created } = installStubNotification('granted');
  const host = makeHost(undefined);
  host.scheduleOrShow(sampleReq('same', { trigger: trigger(1, { valueI64: 5n }) }));
  host.scheduleOrShow(sampleReq('same', { title: 'Now' }));
  assert.deepEqual(host.listPending(), []);
  mock.timers.tick(10_000);
  assert.deepEqual(created.map((n) => n.title), ['Now']);
});

test('UnixTimestampMs in the past fires at once; far-future waits re-arm in capped setTimeout steps', () => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 5_000 });
  const { created } = installStubNotification('granted');
  const host = makeHost(undefined);
  host.scheduleOrShow(sampleReq('past', { trigger: trigger(2, { valueI64: 1_000n }) }));
  mock.timers.tick(0);
  assert.equal(created.length, 1);

  const far = 5_000 + 2 * MAX_TIMEOUT_MS + 123;
  host.scheduleOrShow(sampleReq('far', { trigger: trigger(2, { valueI64: BigInt(far) }) }));
  mock.timers.tick(MAX_TIMEOUT_MS);
  mock.timers.tick(MAX_TIMEOUT_MS);
  assert.equal(created.length, 1, 'must not fire early when the delay exceeds the setTimeout cap');
  assert.deepEqual(host.listPending().map((p) => p.nextFireUnixMs), [BigInt(far)]);
  mock.timers.tick(123);
  assert.equal(created.length, 2);

  // Delays beyond the largest Date clamp instead of overflowing i64 in `listPending`.
  host.scheduleOrShow(sampleReq('eon', { trigger: trigger(1, { valueI64: 9_000_000_000_000_000n }) }));
  assert.deepEqual(host.listPending().map((p) => p.nextFireUnixMs), [8_640_000_000_000_000n]);
});

test('calendar triggers compute the next local wall time, including weekdays and DST', () => {
  const tz = process.env.TZ;
  try {
    process.env.TZ = 'UTC';
    const mon = Date.UTC(2026, 11, 7, 10, 0); // Monday 2026-12-07 10:00 UTC
    assert.equal(firstFireMs(trigger(3, { hour: 9, minute: 30 }), mon), Date.UTC(2026, 11, 8, 9, 30));
    assert.equal(firstFireMs(trigger(3, { hour: 10, minute: 1 }), mon), Date.UTC(2026, 11, 7, 10, 1));
    assert.equal(firstFireMs(trigger(3, { hour: 10, minute: 0 }), mon), Date.UTC(2026, 11, 8, 10, 0));
    assert.equal(firstFireMs(trigger(4, { hour: 8, minute: 0, weekday: 7 }), mon), Date.UTC(2026, 11, 13, 8, 0));
    assert.equal(firstFireMs(trigger(4, { hour: 11, minute: 0, weekday: 1 }), mon), Date.UTC(2026, 11, 7, 11, 0));
    assert.equal(firstFireMs(trigger(4, { hour: 9, minute: 0, weekday: 1 }), mon), Date.UTC(2026, 11, 14, 9, 0));
    const weekly = trigger(4, { hour: 9, minute: 0, weekday: 1, repeats: true });
    assert.equal(repeatFireMs(weekly, Date.UTC(2026, 11, 14, 9, 0), Date.UTC(2026, 11, 14, 9, 0)), Date.UTC(2026, 11, 21, 9, 0));

    // Europe/Berlin springs forward on 2027-03-28: 09:00 local stays 09:00 local (07:00 UTC).
    process.env.TZ = 'Europe/Berlin';
    const before = Date.UTC(2027, 2, 27, 8, 0); // 09:00 CET Saturday
    assert.equal(nextCalendarMs(before, 9, 0, 0), Date.UTC(2027, 2, 28, 7, 0));

    // It falls back on 2026-10-25: 02:30 local happens at 00:30 UTC (CEST) and 01:30 UTC (CET).
    // A one-shot made between them still fires today at the second 02:30; a repeating one that
    // fired at the first moves on to tomorrow.
    const between = Date.UTC(2026, 9, 25, 1, 0);
    assert.equal(firstFireMs(trigger(3, { hour: 2, minute: 30 }), between), Date.UTC(2026, 9, 25, 1, 30));
    assert.equal(firstFireMs(trigger(3, { hour: 2, minute: 30, repeats: true }), between), Date.UTC(2026, 9, 26, 1, 30));
    const firedFirst = Date.UTC(2026, 9, 25, 0, 30);
    assert.equal(repeatFireMs(trigger(3, { hour: 2, minute: 30, repeats: true }), firedFirst, firedFirst), Date.UTC(2026, 9, 26, 1, 30));
    // After both occurrences have passed the next day is the answer either way.
    assert.equal(firstFireMs(trigger(3, { hour: 2, minute: 30 }), Date.UTC(2026, 9, 25, 2, 0)), Date.UTC(2026, 9, 26, 1, 30));
  } finally {
    if (tz === undefined) delete process.env.TZ;
    else process.env.TZ = tz;
  }
});

test('invalid triggers are rejected and pending schedules are bounded by the policy', () => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 0 });
  installStubNotification('granted');
  const host = makeHost(undefined);
  for (const bad of [
    trigger(1, { valueI64: 0n }),
    trigger(1, { valueI64: 30n, repeats: true }),
    trigger(2, { valueI64: -1n }),
    trigger(2, { valueI64: 10n, repeats: true }),
    trigger(3, { hour: 24 }),
    trigger(3, { minute: 60 }),
    trigger(4, { weekday: 0 }),
    trigger(4, { weekday: 8 }),
    trigger(9),
  ]) {
    assert.throws(() => host.scheduleOrShow(sampleReq('bad', { trigger: bad })), hasCode(rt.InvalidArg), JSON.stringify(bad, (_, v) => (typeof v === 'bigint' ? `${v}` : v)));
  }
  assert.deepEqual(host.listPending(), []);

  const cap = NvNotificationsPolicy.maxNotificationPendingList;
  for (let i = 0; i <= cap; i += 1) host.scheduleOrShow(sampleReq(`p-${i}`, { trigger: trigger(1, { valueI64: 100n }) }));
  const pending = host.listPending();
  assert.equal(pending.length, cap);
  assert.equal(pending[0].id, 'p-1');
  assert.equal(pending[cap - 1].id, `p-${cap}`);
});

test('dispose stops scheduled timers; a denied permission at fire time drops the delivery', () => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: 0 });
  const { created, StubNotification } = installStubNotification('granted');
  const host = makeHost(undefined);
  host.scheduleOrShow(sampleReq('a', { trigger: trigger(1, { valueI64: 1n }) }));
  host.dispose();
  mock.timers.tick(5_000);
  assert.equal(created.length, 0);
  assert.deepEqual(host.listPending(), []);

  const other = makeHost(undefined);
  other.scheduleOrShow(sampleReq('b', { trigger: trigger(1, { valueI64: 1n }) }));
  StubNotification.permission = 'denied';
  mock.timers.tick(1_000);
  assert.equal(created.length, 0);
  assert.deepEqual(other.listPending(), []);
});

test('live notifications format progress, enforce monotonic rev, and update silently in place', () => {
  const { created } = installStubNotification('granted');
  const host = makeHost(undefined);
  const mkLive = (rev, value, compactLabel = null) => ({
    phase: 0,
    rev,
    compactLabel,
    progress: { value, accentRgba: null, segments: [], milestones: [], fillByProgress: null, icons: null },
    timer: null,
    staleAfterEpochS: null,
    dismissAfterEpochS: null,
    kind: null,
    stateBytes: new Uint8Array(0),
  });

  host.scheduleOrShow(sampleReq('dl-1', { subtitle: null, body: 'Downloading', live: mkLive(2n, 0.5, '50%') }));
  assert.equal(created.length, 1);
  assert.equal(created[0].options.tag, 'dl-1');
  assert.equal(created[0].options.silent, false);
  assert.equal(created[0].options.renotify, undefined);
  assert.ok(created[0].options.body.includes('50%'));
  assert.ok(created[0].options.body.includes('█████░░░░░ 50%'));

  // Stale rev < last_rev is ignored.
  host.scheduleOrShow(sampleReq('dl-1', { subtitle: null, body: 'Stale', live: mkLive(1n, 0.1, '10%') }));
  assert.equal(created.length, 1);

  // Newer rev updates silently in place with tag + renotify: false + silent: true.
  host.scheduleOrShow(sampleReq('dl-1', { subtitle: null, body: 'Almost done', live: mkLive(3n, 0.8, '80%') }));
  assert.equal(created.length, 2);
  assert.equal(created[1].options.tag, 'dl-1');
  assert.equal(created[1].options.silent, true);
  assert.equal(created[1].options.renotify, false);
  assert.ok(created[1].options.body.includes('████████░░ 80%'));
});
