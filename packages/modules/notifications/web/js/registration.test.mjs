import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';

import {
  cleanup, hasCode, installBroadcastHub, installServiceWorker, installStubNotification,
  makeHost, rt, sampleReq, settle, visibleNotifications,
} from './fixtures.mjs';
import { ensureRegistration } from './push.js';
import { registerNotificationsServiceWorker } from './host.js';

afterEach(cleanup);

test('registration identity includes scope, including a narrower installation of the same script', async () => {
  const env = installServiceWorker({ scope: 'https://app.example.test/inbox/' });
  await registerNotificationsServiceWorker('/nv-notifications-sw.js');
  assert.deepEqual(env.registrationOptions, [{ scope: '/' }]);
  await registerNotificationsServiceWorker('/nv-notifications-sw.js', '/other/');
  assert.deepEqual(env.registrationOptions, [{ scope: '/' }, { scope: '/other/' }]);
});

test('an explicit startup scope survives Web Push subscription and duplicate registrations', async () => {
  const env = installServiceWorker();
  const task = registerNotificationsServiceWorker('/worker.js', '/app/');
  const registration = await ensureRegistration(env.container, '/worker.js');
  assert.equal(await task, registration);
  assert.equal(registerNotificationsServiceWorker('/worker.js', '/app/'), task);
  assert.deepEqual(env.registrationOptions, [{ scope: '/app/' }]);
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

for (const state of ['missing', 'redundant']) {
  for (const entry of ['startup', 'push']) {
    test(entry + ' does not reuse a cached registration whose worker is ' + state, async () => {
      const env = installServiceWorker();
      const path = '/nv-notifications-sw.js';
      const original = await registerNotificationsServiceWorker(path);
      if (state === 'missing') original.active = null;
      else original.active.state = 'redundant';
      const replacement = { ...original, active: { ...env.workerHandle, state: 'activated' } };
      env.container.register = async () => replacement;
      const next = entry === 'startup'
        ? await registerNotificationsServiceWorker(path)
        : await ensureRegistration(env.container, path);
      assert.equal(next, replacement);
      assert.equal(next.active.state, 'activated');
    });
  }
}
