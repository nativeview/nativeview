import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';

import { action, cleanup, connected, makeHost, pushData, sampleReq, setGlobal, settle, visibleNotifications } from './fixtures.mjs';
import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';
import { CHANNEL } from './sw_bridge.js';

afterEach(cleanup);

const TYPE = 'message.notification.navigate';
const ORIGIN = 'https://app.example.test';

async function page(options) {
  const state = await connected(options);
  const { env } = state;
  const messages = [];
  const historyCalls = [];
  const navigations = [];
  const events = new EventTarget();
  setGlobal('window', events);
  setGlobal('history', {
    state: { entry_id: 1 },
    replaceState: (state, _title, url) => historyCalls.push(['replace', url, state]),
    pushState: (state, _title, url) => historyCalls.push(['push', url, state]),
  });
  setGlobal('PopStateEvent', class extends Event {
    constructor(type, init) {
      super(type);
      this.state = init.state;
    }
  });
  location.replace = (url) => navigations.push(['replace', url]);
  location.assign = (url) => navigations.push(['assign', url]);
  env.container.addEventListener('message', ({ data }) => {
    if (data.type === TYPE) messages.push(data);
  });
  return { ...state, messages, historyCalls, navigations, events };
}

async function pushClick({ env, worker }, payload, action = '') {
  await worker.dispatch('push', { data: pushData({ id: 'notice', title: 'Update', ...payload }) });
  const [notification] = visibleNotifications(env);
  await worker.dispatch('notificationclick', { notification, action });
  await settle();
}

test('the focused app tab receives one direct navigation and one click, with conditional history replacement', async () => {
  const state = await page();
  const { env, host, events, messages, historyCalls } = state;
  const other = [];
  env.windowClients.unshift(
    { id: 'out', url: 'https://other.example.test/', focused: true, postMessage: (msg) => other.push(msg) },
    { id: 'hidden', url: ORIGIN + '/', focused: false, postMessage: (msg) => other.push(msg) },
  );
  const arrivals = [];
  events.addEventListener('popstate', (event) => arrivals.push(event.state));
  await pushClick(state, { notification: { navigate: '/orders/42?from=push#info' } });
  await pushClick(state, { url: '/chat', replace: false });
  const order = ORIGIN + '/orders/42?from=push#info';
  assert.equal(env.pageClient.focusCalls, 2);
  assert.deepEqual(env.opened, []);
  assert.deepEqual(other.filter((msg) => msg.type === TYPE || msg.type === 'event'), []);
  assert.deepEqual(messages.map(({ nv, url, replace }) => [nv, url, replace]), [
    [CHANNEL, order, true], [CHANNEL, ORIGIN + '/chat', false],
  ]);
  assert.deepEqual(historyCalls, [['replace', order, null], ['push', ORIGIN + '/chat', null]]);
  assert.deepEqual(arrivals, [null, null], 'a notification cannot reuse the previous router entry id');
  assert.deepEqual(host.pollEvents().map((r) => r.url), ['/orders/42?from=push#info', '/chat']);
});

const external = 'https://accounts.example.test:8443';
const trustedScript = ORIGIN + '/worker.js?nvNavigateOrigin=' + encodeURIComponent(external) +
  '&nvNavigateOrigin=http://evil.com&nvNavigateOrigin=https://wrong.example.test/path';

test('only exact HTTPS origins from the installed worker may open externally, on warm and cold clicks', async () => {
  const state = await page({ sw: { scriptURL: trustedScript } });
  const { env, host, messages, navigations } = state;
  const url = external + '/settings';
  await pushClick(state, { notification: { navigate: url, replace: true } });
  await pushClick(state, { url, replace: false });
  assert.deepEqual(navigations, [['replace', url], ['assign', url]]);
  assert.deepEqual(host.pollEvents().map((r) => r.url), [url, url]);
  assert.deepEqual(host.pollPushMessages().map((m) => m.url), [url, url]);

  env.windowClients = [];
  await state.worker.dispatch('push', { data: pushData({ id: 'outside', title: 'Update', url }) });
  const held = state.worker.fire('notificationclick', { notification: visibleNotifications(env)[0], action: '' });
  await settle();
  const handoffs = [];
  await state.worker.dispatch('message', {
    data: { nv: CHANNEL, type: 'claim' },
    source: { id: 'different-tab', postMessage: (m) => handoffs.push(...m.items) },
  });
  await Promise.all(held);
  assert.deepEqual(handoffs, [], 'an external open must not replay the click into an unrelated tab');
  assert.deepEqual(env.opened, [url]);
  assert.equal(messages.length, 2, 'openWindow has already navigated the new window');
});

test('same-origin and subdirectory cold launches resolve against scope, with no second navigation', async () => {
  const scope = ORIGIN + '/inbox/';
  const state = await page({ sw: { scope } });
  state.env.windowClients = [
    { url: ORIGIN + '/elsewhere', focused: true, postMessage: assert.fail },
    { url: scope + 'frame', frameType: 'nested', focused: true, postMessage: assert.fail },
  ];
  await pushClick(state, { notification: { navigate: 'threads/7?type=new#first', replace: false } });
  assert.deepEqual(state.env.opened, [scope + 'threads/7?type=new#first']);
  assert.deepEqual(state.messages, []);
  assert.equal(state.host.pollEvents().length, 1);
});

const rejected = [
  'javascript:alert(1)', 'JaVaScRiPt:alert(1)', 'data:text/html,x', 'blob:' + ORIGIN + '/token',
  'file:///path', 'http://evil.com', '//evil.com', '//app.example.test/a', '///evil.com',
  'https://other.example.test/', 'https://accounts.example.test/', 'https://wrong.example.test/path',
  'https://user:pass@app.example.test/', 'https://accounts.example.test.evil.com:8443/',
  'https://[', '/\\evil.com', '\\\\evil.com', '/x\nbad', '\u0000/path', 'ht\ttps://evil.com/',
  '\u200b/hidden', ' /space', '/path\r\n', 'https:////app.example.test/new', 'https:bad', 'https:/bad',
  '/%5cevil.com', '/%2Fevil.com', '%2f%2fevil.com', '/x%0d%0aevil', 'https://app.example.test/%00x',
];

test('push data cannot widen navigation policy or pass unsafe links to the router', async () => {
  const state = await page({ sw: { scriptURL: trustedScript } });
  for (const url of rejected) {
    await pushClick(state, { url, allowedOrigins: ['https://other.example.test'], replace: true });
    assert.equal(state.host.pollEvents()[0].url, null, JSON.stringify(url));
    assert.equal(state.host.pollPushMessages()[0].url, null, JSON.stringify(url));
    assert.deepEqual(state.messages, [], JSON.stringify(url));
    state.env.windowClients = [];
    await pushClick(state, { notification: { navigate: url } });
    assert.equal(state.env.opened.pop(), ORIGIN + '/', JSON.stringify(url));
    state.host.pollEvents();
    state.host.pollPushMessages();
  }
  assert.deepEqual(state.historyCalls, []);
  assert.deepEqual(state.navigations, []);
});

test('page ignores untrusted sources, handoff replays, broadcasts, invalid destinations and duplicate envelopes', async () => {
  const { env, hub, historyCalls, navigations, host } = await page();
  const url = ORIGIN + '/account';
  let seq = 0;
  const message = (fields) => ({ nv: CHANNEL, type: TYPE, boot: 'test', seq: ++seq, url, replace: true, ...fields });
  const send = env.pageClient.postMessage;
  const foreign = new hub.HubChannel(CHANNEL);
  foreign.postMessage(message());
  send({ nv: CHANNEL, type: 'handoff', items: [message()] });
  for (const invalid of [...rejected, external + '/', null, {}, 10]) send(message({ url: invalid }));
  send(message({ nv: 'other' }));
  send(message({ replace: 'false' }));
  send(message({ seq: '7' }));
  for (const patch of [{ source: {} }, { source: null }, { origin: 'https://foreign.test' }]) {
    env.container.dispatchEvent(Object.assign(new Event('message'), {
      data: message(), origin: ORIGIN, source: env.workerHandle, ...patch,
    }));
  }
  await settle();
  assert.deepEqual(historyCalls, []);
  assert.deepEqual(navigations, []);
  const valid = message();
  send(valid);
  send(valid);
  await settle();
  assert.deepEqual(historyCalls, [['replace', url, null]]);
  host.dispose();
  send(message());
  await settle();
  assert.equal(historyCalls.length, 1);
});

test('one cancellable request per page even with multiple host instances', async () => {
  const state = await page();
  makeHost();
  await settle();
  const requests = [];
  state.events.addEventListener(TYPE, (event) => {
    requests.push(event.detail);
    event.preventDefault();
  });
  await pushClick(state, { url: '/chat', replace: false });
  assert.deepEqual(requests, [{ url: ORIGIN + '/chat', replace: false }]);
  assert.deepEqual(state.historyCalls, []);
});

test('background actions never focus or navigate, and same-URL clicks do not duplicate history', async () => {
  const { env, host, worker, messages, historyCalls } = await page();
  host.scheduleOrShow(sampleReq('archive', { url: '/folder', actions: [action('save', 'Save', { foreground: false })] }));
  await settle();
  await worker.dispatch('notificationclick', { notification: visibleNotifications(env)[0], action: 'save' });
  await pushClick({ env, worker }, {
    url: '/chat', actions: [{ id: 'mute', label: 'Mute', foreground: false }],
  }, 'mute');
  assert.equal(env.pageClient.focusCalls, 0);
  assert.deepEqual(messages, []);
  await pushClick({ env, worker }, { url: '/', replace: false });
  assert.equal(env.pageClient.focusCalls, 1);
  assert.deepEqual(historyCalls, []);
});

function vanishedTab() {
  return {
    url: ORIGIN + '/', id: 'gone', focused: true,
    focus: async () => { throw new DOMException('Closed', 'InvalidStateError'); },
    postMessage: () => { throw new DOMException('Closed', 'InvalidStateError'); },
  };
}

test('a tab lost between matching and posting falls back to one new window', async () => {
  const state = await page();
  const { env, worker } = state;
  await worker.dispatch('push', { data: pushData({ id: 'vanished', title: 'Update', url: '/inbox' }) });
  env.windowClients = [vanishedTab()];
  await worker.dispatch('notificationclick', { notification: visibleNotifications(env)[0], action: '' });
  assert.deepEqual(env.opened, [ORIGIN + '/inbox']);
  assert.deepEqual(state.messages, []);
  assert.equal(state.host.pollEvents().length, 1);
});

function sendWorkerLinks(env, source, url, boot) {
  const post = (seq, fields) => env.pageClient.postMessage({ nv: CHANNEL, boot, seq, ...fields }, source);
  post(1, { type: 'event', record: { id: boot, kind: 1, url } });
  post(2, { type: 'push', message: { id: boot, url } });
  post(3, { type: TYPE, url, replace: false });
}

test('an uncontrolled first visit releases queued links only after adopting the installed worker', async () => {
  const { env, host, navigations } = await page({ sw: { active: false, controller: false, scriptURL: trustedScript } });
  const url = external + '/first';
  sendWorkerLinks(env, env.workerHandle, url, 'queued');
  await settle();
  assert.equal(env.container.started, 0);
  assert.deepEqual(host.pollEvents(), []);
  env.activate();
  await settle();
  env.container.dispatchEvent(new Event('controllerchange'));
  await settle();
  assert.equal(env.container.started, 1);
  assert.deepEqual(host.pollEvents().map((r) => r.url), [url]);
  assert.deepEqual(host.pollPushMessages().map((r) => r.url), [url]);
  assert.deepEqual(navigations, [['assign', url]]);
});

test('controller and successor each use their own installed origin policy during a worker update', async () => {
  const { env, host, navigations } = await page({ sw: { scriptURL: trustedScript } });
  const controller = env.container.controller;
  const successorOrigin = 'https://login.example.test';
  const successor = { ...controller, scriptURL: ORIGIN + '/v2.js?nvNavigateOrigin=' + encodeURIComponent(successorOrigin) };
  env.registration.active = successor;
  const first = external + '/first';
  const second = successorOrigin + '/second';
  sendWorkerLinks(env, controller, first, 'v1');
  sendWorkerLinks(env, successor, second, 'v2');
  sendWorkerLinks(env, controller, second, 'wrong-worker');
  sendWorkerLinks(env, { ...successor }, second, 'unknown-worker');
  await settle();
  assert.deepEqual(navigations, [['assign', first], ['assign', second]]);
  assert.deepEqual(host.pollEvents().map((r) => r.url), [first, second, null]);
  assert.deepEqual(host.pollPushMessages().map((r) => r.url), [first, second, null]);
});

for (const foreground of [true, false]) {
  test('a closed focused tab falls through to the visible tab for ' + (foreground ? 'a click' : 'a background action'), async () => {
    const { env, host, worker, messages } = await page();
    const actions = [action('save', 'Save', { foreground })];
    host.scheduleOrShow(sampleReq('fallback', { url: '/inbox', actions }));
    await settle();
    env.pageClient.focused = false;
    const hidden = [];
    env.windowClients = [
      { id: 'hidden', url: ORIGIN + '/', visibilityState: 'hidden', postMessage: (msg) => hidden.push(msg) },
      env.pageClient, vanishedTab(),
    ];
    const held = worker.fire('notificationclick', { notification: visibleNotifications(env)[0], action: 'save' });
    await settle();
    assert.deepEqual(env.opened, []);
    assert.deepEqual(hidden, []);
    assert.equal(env.pageClient.focusCalls, foreground ? 1 : 0);
    assert.deepEqual(host.pollEvents().map((e) => [e.id, e.foreground]), [['fallback', foreground]]);
    assert.equal(messages.length, foreground ? 1 : 0);
    await Promise.all(held);
  });
}

test('internal spaces remain in router links and become percent escapes in navigation targets', async () => {
  const state = await page();
  const url = '/search?q=hello world';
  await pushClick(state, { url });
  assert.equal(state.host.pollPushMessages()[0].url, url);
  assert.equal(state.host.pollEvents()[0].url, url);
  assert.equal(state.messages[0].url, ORIGIN + '/search?q=hello%20world');
  state.env.windowClients = [];
  await pushClick(state, { url });
  assert.deepEqual(state.env.opened, [ORIGIN + '/search?q=hello%20world']);
});

test('both worker and page enforce the byte cap after resolving against the origin and escaping UTF-8', async () => {
  const state = await page();
  const { host, messages, env } = state;
  const cap = NvNotificationsPolicy.maxNotificationUrlBytes;
  const exact = '/' + 'x'.repeat(cap - ORIGIN.length - 1);
  await pushClick(state, { url: exact });
  assert.equal(messages.pop().url.length, cap);
  host.pollEvents();
  host.pollPushMessages();
  for (const url of [exact + 'x', '/' + 'é'.repeat(400), '/space\u00a0', '/search?q=one\ttwo', '/abc\u202e']) {
    await pushClick(state, { url });
    assert.equal(host.pollEvents()[0].url, null);
    assert.equal(host.pollPushMessages()[0].url, null);
    assert.equal(messages.length, 0);
    env.windowClients = [];
    await pushClick(state, { url });
    assert.equal(env.opened.pop(), ORIGIN + '/');
    host.pollEvents();
    host.pollPushMessages();
  }
  env.pageClient.postMessage({ nv: CHANNEL, type: 'event', boot: 'bad', seq: 1, record: { id: 'a', kind: 1, url: exact + 'x' } });
  await settle();
  assert.equal(host.pollEvents()[0].url, null);
});
