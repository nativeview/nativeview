#!/usr/bin/env node
/**
 * Live headless-Chrome check of the browser notifications host against the real Service Worker
 * (`packages/modules/notifications/web/js/service-worker.js`) on `http://127.0.0.1` (a secure
 * context): registration, `showNotification` delivery with actions, click / action / dismiss
 * relays, a CDP-delivered push (`ServiceWorker.deliverPushMessage`), the cold-launch handoff,
 * session scheduling, badges, and `registerPush`.
 *
 * Usage: `cargo xtask codegen abi` once, then
 *   node packages/modules/notifications/example/web/e2e.mjs [--screenshot out.png]
 *
 * Chrome cannot click a system notification over CDP, so clicks and closes are dispatched inside
 * the worker as `NotificationEvent`s on notifications the browser really created.
 */

import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  CdpClient,
  MIME_TYPES,
  connectFirstPage,
  evalJs,
  findChromeBinary,
  launchHeadlessChrome,
  stopChrome,
} from '../../../../../hosts/web-shell/e2e/cdp.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const jsDir = path.resolve(here, '../../web/js');
const screenshotArg = process.argv.indexOf('--screenshot');
const screenshotPath = screenshotArg > 0 ? process.argv[screenshotArg + 1] : null;

if (!fs.existsSync(path.join(jsDir, 'nv_notifications_policy.generated.js'))) {
  console.error('Missing generated policy module: run `cargo xtask codegen abi` first.');
  process.exit(2);
}

/** Test page: the host module plus a minimal stand-in for the wasm host runtime. */
const PAGE = `<!doctype html>
<meta charset="utf-8">
<title>Notifications SW E2E</title>
<style>
  body { font: 14px -apple-system, system-ui, sans-serif; margin: 24px; background: #0b101b; color: #e2e8f0; }
  h1 { font-size: 16px; } table { border-collapse: collapse; width: 100%; }
  td { border-top: 1px solid #1e293b; padding: 6px 8px; vertical-align: top; }
  td:first-child { color: #94a3b8; width: 32%; } .ok { color: #4ade80; } .fail { color: #f87171; }
</style>
<h1>nativeview-notifications web host + Service Worker</h1>
<table id="log"></table>
<script type="module">
  import { createNotificationsHost } from '/js/host.js';
  const status = { Unsupported: -2, PermissionDenied: -3, InvalidArg: -4, NotFound: -5, Cancelled: -6, IoError: -7 };
  const fail = (code, message) => Object.assign(new Error(message), { code });
  const rt = Object.freeze({
    ...status,
    fail,
    fromDomError: (err, fallback) => fail(fallback, String(err && err.name) + ': ' + String(err && err.message)),
    utf8ByteLen: (s) => new TextEncoder().encode(s).byteLength,
  });
  const events = [];
  const record = (kind) => (value) => (events.push([kind, value]), 0);
  window.nv = {
    events,
    createNotificationsHost,
    rt,
    sink: { clicked: record('clicked'), dismissed: record('dismissed'), pushTokenChanged: record('pushTokenChanged'), pushReceived: record('pushReceived') },
    row(label, value, ok = true) {
      const tr = document.createElement('tr');
      tr.innerHTML = '<td></td><td></td>';
      tr.children[0].textContent = label;
      tr.children[1].textContent = value;
      tr.children[1].className = ok ? 'ok' : 'fail';
      document.getElementById('log').append(tr);
    },
  };
  window.nvReady = navigator.serviceWorker.register('/nv-notifications-sw.js').then(() => navigator.serviceWorker.ready);
</script>`;

function startServer() {
  return new Promise((resolve, reject) => {
    const server = http.createServer((req, res) => {
      const { pathname } = new URL(req.url || '/', 'http://127.0.0.1');
      let file = null;
      if (pathname === '/' || pathname === '/index.html') {
        res.writeHead(200, { 'Content-Type': MIME_TYPES['.html'], 'Cache-Control': 'no-store' });
        res.end(PAGE);
        return;
      }
      if (pathname === '/nv-notifications-sw.js') file = path.join(jsDir, 'service-worker.js');
      else if (/^\/js\/[\w.-]+\.js$/.test(pathname)) file = path.join(jsDir, pathname.slice(4));
      if (!file || !fs.existsSync(file)) {
        res.writeHead(404);
        res.end('Not Found');
        return;
      }
      res.writeHead(200, { 'Content-Type': MIME_TYPES['.js'], 'Cache-Control': 'no-store' });
      fs.createReadStream(file).pipe(res);
    });
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => resolve({ server, port: server.address().port }));
  });
}

/** Polls `expression` in `cdp` until it returns a truthy value. */
async function waitFor(cdp, expression, label, timeoutMs = 10_000) {
  const deadline = Date.now() + timeoutMs;
  let last;
  for (;;) {
    const value = await evalJs(cdp, expression).catch((err) => {
      last = err;
      return undefined;
    });
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${label} (last: ${last?.message ?? JSON.stringify(value)})`);
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

/** A CDP session on the origin's Service Worker target. */
async function connectWorker(chrome) {
  for (let i = 0; i < 50; i += 1) {
    const targets = await (await fetch(`http://127.0.0.1:${chrome.debugPort}/json/list`)).json();
    const target = targets.find((t) => t.type === 'service_worker' && t.url.endsWith('/nv-notifications-sw.js'));
    if (target?.webSocketDebuggerUrl) {
      const cdp = new CdpClient(target.webSocketDebuggerUrl);
      await cdp.connect();
      await cdp.send('Runtime.enable');
      return cdp;
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error('Service Worker target not found');
}

/** Dispatches a `NotificationEvent` on the worker for the notification tagged `tag`. */
function workerNotificationEvent(sw, type, tag, action = '', reply = null) {
  return evalJs(
    sw,
    `self.registration.getNotifications({ tag: ${JSON.stringify(tag)} }).then((ns) => {
      if (!ns[0]) return 'missing';
      self.dispatchEvent(new NotificationEvent(${JSON.stringify(type)}, { notification: ns[0], action: ${JSON.stringify(action)}, reply: ${JSON.stringify(reply)} }));
      return 'dispatched';
    })`,
  );
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/**
 * Reads the notification tagged `tag` once, after every show settled: Chromium's
 * `getNotifications()` permanently drops records it reads before they are displayed, so polling
 * it during a show would lose them (`docs/UPSTREAM.md`).
 */
async function shownNotification(page, tag) {
  await waitFor(page, `window.host && host.showing.size === 0`, 'host shows settled');
  await sleep(1_500);
  return evalJs(
    page,
    `navigator.serviceWorker.ready.then((r) => r.getNotifications({ tag: ${JSON.stringify(tag)} })).then((ns) => ns[0] ? { title: ns[0].title, body: ns[0].body, actions: ns[0].actions.map((a) => a.action), data: ns[0].data } : null)`,
  );
}

const results = [];
async function step(label, fn) {
  const started = Date.now();
  try {
    const detail = await fn();
    results.push({ label, ok: true, detail: detail ?? '' });
    console.log(`ok   ${label} (${Date.now() - started} ms)${detail ? ` — ${detail}` : ''}`);
  } catch (err) {
    results.push({ label, ok: false, detail: String(err?.message ?? err) });
    console.log(`FAIL ${label}: ${err?.stack ?? err}`);
  }
}

async function main() {
  const { server, port } = await startServer();
  const origin = `http://127.0.0.1:${port}`;
  const chrome = await launchHeadlessChrome(findChromeBinary());
  let page = null;
  let sw = null;
  let browser = null;
  const pageErrors = [];
  try {
    browser = new CdpClient(chrome.browserWsUrl);
    await browser.connect();
    await browser.send('Browser.grantPermissions', { origin, permissions: ['notifications'] });

    page = await connectFirstPage(chrome);
    await page.send('Runtime.enable');
    await page.send('Page.enable');
    await page.send('ServiceWorker.enable');
    /** @type {Map<string, string>} scope -> registrationId */
    const registrations = new Map();
    page.on('ServiceWorker.workerRegistrationUpdated', ({ registrations: regs }) => {
      for (const r of regs) if (!r.isDeleted) registrations.set(r.scopeURL, r.registrationId);
    });
    page.on('Runtime.exceptionThrown', (p) => pageErrors.push(p?.exceptionDetails?.exception?.description ?? p?.exceptionDetails?.text));
    await page.send('Page.navigate', { url: `${origin}/` });
    await waitFor(page, `typeof window.nv === 'object' && window.nvReady !== undefined`, 'test page');

    await step('service worker registers and activates', async () => {
      return waitFor(page, `nvReady.then((r) => r.active && r.active.state === 'activated' && r.active.state)`, 'activation');
    });

    await step('host adopts the registration (capabilities)', async () => {
      await evalJs(page, `window.host = nv.createNotificationsHost(nv.sink, nv.rt); true`);
      const caps = await waitFor(page, `(() => { const c = host.capabilities(); return c.supportsActionButtons && c; })()`, 'adoption');
      assert.equal(caps.supportsRemotePush, true);
      assert.equal(caps.pushTransport, 3);
      assert.equal(caps.supportsAppBadge, true);
      assert.equal(await evalJs(page, `host.checkPermission()`), 2);
      return `maxActions=${caps.maxActions} maxAttachments=${caps.maxAttachments} badge=${caps.supportsAppBadge}`;
    });

    await step('scheduleOrShow delivers through showNotification', async () => {
      await evalJs(page, `host.scheduleOrShow(${JSON.stringify(request('order-42', {
        url: '/orders/42',
        data: [{ key: 'order', value: '42' }],
        actions: [action('open', 'Open'), action('archive', 'Archive', false)],
      }))}); true`);
      assert.deepEqual(await evalJs(page, `host.listDelivered()`), ['order-42']);
      const shown = await shownNotification(page, 'order-42');
      assert.ok(shown, 'listed by getNotifications()');
      assert.equal(shown.title, 'Build done');
      assert.equal(shown.body, 'CI\nAll tests passed');
      assert.deepEqual(shown.actions, ['open', 'archive']);
      assert.deepEqual(shown.data.nvBackground, ['archive']);
      return `actions=${shown.actions.join(',')}`;
    });

    sw = await connectWorker(chrome);

    await step('action click relays clicked(actionId, actionIndex, url, data) once', async () => {
      assert.equal(await workerNotificationEvent(sw, 'notificationclick', 'order-42', 'open'), 'dispatched');
      const ev = await waitFor(page, `nv.events.find(([k, v]) => k === 'clicked' && v.id === 'order-42')`, 'clicked event');
      assert.deepEqual(ev[1], { kind: 1, id: 'order-42', actionId: 'open', actionIndex: 0, replyText: null, url: '/orders/42', data: [{ key: 'order', value: '42' }], isRemote: false, foreground: true });
      await sleep(300);
      assert.equal(await evalJs(page, `nv.events.filter(([k]) => k === 'clicked').length`), 1, 'de-duplicated');
      assert.deepEqual(await evalJs(page, `host.pollEvents().map((e) => e.actionId)`), ['open']);
      assert.equal(await shownNotification(page, 'order-42'), null, 'the worker closed it');
      assert.deepEqual(await evalJs(page, `host.listDelivered()`), []);
    });

    await step('background action click relays foreground: false', async () => {
      await evalJs(page, `host.scheduleOrShow(${JSON.stringify(request('order-43', {
        url: '/orders/43',
        actions: [action('open', 'Open'), action('archive', 'Archive', false)],
      }))}); true`);
      assert.ok(await shownNotification(page, 'order-43'));
      assert.equal(await workerNotificationEvent(sw, 'notificationclick', 'order-43', 'archive'), 'dispatched');
      const ev = await waitFor(page, `nv.events.find(([k, v]) => k === 'clicked' && v.id === 'order-43')`, 'background click');
      assert.equal(ev[1].actionId, 'archive');
      assert.equal(ev[1].actionIndex, 1);
      assert.equal(ev[1].foreground, false);
      assert.deepEqual(await evalJs(page, `host.pollEvents().map((e) => [e.actionId, e.foreground])`), [['archive', false]]);
      return 'foreground=false';
    });

    await step('text-input action relays replied; a button click with an empty reply stays clicked', async () => {
      const show = (id) =>
        evalJs(page, `host.scheduleOrShow(${JSON.stringify(request(id, { actions: [action('reply', 'Reply', false, 1), action('like', 'Like', false)] }))}); true`);
      await show('chat-1');
      const shown = await shownNotification(page, 'chat-1');
      assert.deepEqual(shown.data.nvTextActions, ['reply']);
      assert.equal(await workerNotificationEvent(sw, 'notificationclick', 'chat-1', 'reply', 'on my way'), 'dispatched');
      const reply = await waitFor(page, `nv.events.find(([k, v]) => k === 'clicked' && v.id === 'chat-1')`, 'reply event');
      assert.deepEqual([reply[1].kind, reply[1].actionId, reply[1].replyText, reply[1].foreground], [3, 'reply', 'on my way', false]);
      await show('chat-2');
      assert.ok(await shownNotification(page, 'chat-2'));
      // Chromium sends `reply: ''` with every button click.
      assert.equal(await workerNotificationEvent(sw, 'notificationclick', 'chat-2', 'like', ''), 'dispatched');
      const like = await waitFor(page, `nv.events.find(([k, v]) => k === 'clicked' && v.id === 'chat-2')`, 'button event');
      assert.deepEqual([like[1].kind, like[1].actionId, like[1].replyText], [1, 'like', null]);
      assert.deepEqual(await evalJs(page, `host.pollEvents().map((e) => [e.kind, e.actionId])`), [[3, 'reply'], [1, 'like']]);
      return 'replied + clicked';
    });

    await step('close relays dismissed once', async () => {
      await evalJs(page, `host.scheduleOrShow(${JSON.stringify(request('bye'))}); true`);
      assert.ok(await shownNotification(page, 'bye'));
      await workerNotificationEvent(sw, 'notificationclose', 'bye');
      await waitFor(page, `nv.events.some(([k, v]) => k === 'dismissed' && v === 'bye')`, 'dismissed event');
      await sleep(300);
      assert.equal(await evalJs(page, `nv.events.filter(([k]) => k === 'dismissed').length`), 1);
    });

    const deliverPush = (payload) =>
      page.send('ServiceWorker.deliverPushMessage', { origin, registrationId: registrations.get(`${origin}/`), data: JSON.stringify(payload) });

    await step('CDP push reaches push_received and shows a remote notification', async () => {
      assert.ok(registrations.get(`${origin}/`), 'registration id from ServiceWorker.workerRegistrationUpdated');
      await deliverPush({ id: 'push-1', title: 'New message', body: 'From the push service', url: '/chat/9', data: { thread: '9' }, actions: [{ id: 'reply', label: 'Reply' }] });
      const msg = await waitFor(page, `(() => { const m = nv.events.find(([k]) => k === 'pushReceived'); return m && { ...m[1], receivedUnixMs: typeof m[1].receivedUnixMs }; })()`, 'push_received');
      assert.deepEqual(msg, { id: 'push-1', title: 'New message', body: 'From the push service', url: '/chat/9', silent: false, data: [{ key: 'thread', value: '9' }], receivedUnixMs: 'bigint' });
      assert.equal((await evalJs(page, `host.pollPushMessages().map((m) => m.id)`)).join(), 'push-1');
      const shown = await shownNotification(page, 'push-1');
      assert.equal(shown?.title, 'New message');
      assert.equal(shown.data.nvRemote, true);
      await workerNotificationEvent(sw, 'notificationclick', 'push-1', 'reply');
      const click = await waitFor(page, `nv.events.find(([k, v]) => k === 'clicked' && v.id === 'push-1')`, 'remote click');
      assert.equal(click[1].isRemote, true);
      assert.equal(click[1].foreground, true, 'remote actions carry no background flag');
      assert.equal(click[1].actionId, 'reply');
      assert.equal(click[1].url, '/chat/9');
    });

    await step('foreground policy suppresses pushes while the page is visible', async () => {
      await evalJs(page, `host.setForegroundPresentation({ showBanner: false, playSound: false, updateBadge: true, addToList: false }); true`);
      await sleep(200);
      await deliverPush({ id: 'push-2', title: 'Hidden' });
      await waitFor(page, `nv.events.some(([k, v]) => k === 'pushReceived' && v.id === 'push-2')`, 'push-2 relayed');
      assert.equal(await shownNotification(page, 'push-2'), null);
      await evalJs(page, `host.setForegroundPresentation({ showBanner: true, playSound: true, updateBadge: true, addToList: true }); true`);
      return `visibilityState=${await evalJs(page, 'document.visibilityState')}`;
    });

    await step('session DelaySeconds schedule fires and leaves listPending', async () => {
      const pending = await evalJs(
        page,
        `host.scheduleOrShow({ ...${JSON.stringify(request('soon'))}, trigger: { kind: 1, valueI64: 1n, hour: 0, minute: 0, weekday: 0, repeats: false, exact: false } }); host.listPending().map((p) => p.id + '@' + typeof p.nextFireUnixMs)`,
      );
      assert.deepEqual(pending, ['soon@bigint']);
      await waitFor(page, `host.listPending().length === 0 && host.listDelivered().includes('soon')`, 'timer fired', 5_000);
      assert.equal((await shownNotification(page, 'soon'))?.title, 'Build done');
    });

    await step('badge API accepts set and clear', async () => {
      await evalJs(page, `host.setBadgeCount(3); host.setBadgeCount(null); true`);
    });

    await step('cold launch: a click with no open window is claimed by the next page', async () => {
      await evalJs(page, `host.scheduleOrShow(${JSON.stringify(request('cold', { url: '/orders/7' }))}); true`);
      assert.ok(await shownNotification(page, 'cold'));
      await page.send('Page.navigate', { url: 'about:blank' });
      await waitFor(sw, `self.clients.matchAll({ includeUncontrolled: true, type: 'window' }).then((cs) => cs.length === 0)`, 'no window clients');
      assert.equal(await workerNotificationEvent(sw, 'notificationclick', 'cold'), 'dispatched');
      await sleep(300);
      await page.send('Page.navigate', { url: `${origin}/` });
      await waitFor(page, `typeof window.nv === 'object'`, 'test page reload');
      await evalJs(page, `window.host = nv.createNotificationsHost(nv.sink, nv.rt); true`);
      const ev = await waitFor(page, `nv.events.find(([k, v]) => k === 'clicked' && v.id === 'cold')`, 'handoff click');
      assert.equal(ev[1].url, '/orders/7');
      return 'claimed by the reloaded page';
    });

    await step('registerPush against Chrome PushManager', async () => {
      const key = 'BEl62iUYgUivxIkv69yViEuiBIa-Ib9-SkvMeAtA3LFgDzkrxZJjSgSnfckjBJuBkr3qBUYIHBQFLXYp5Nksh8U';
      const outcome = await page
        .send('Runtime.evaluate', {
          expression: `host.registerPush({ vapidPublicKey: ${JSON.stringify(key)}, serviceWorkerPath: null, requestProvisional: false }).then((r) => ({ ok: true, token: r.token, p256dh: !!r.webPushP256dh, auth: !!r.webPushAuth }), (e) => ({ ok: false, code: e.code, message: e.message }))`,
          awaitPromise: true,
          returnByValue: true,
        }, 90_000)
        .then((r) => r.result.value);
      if (!outcome.ok) {
        // Without a reachable push service Chrome rejects with AbortError, surfaced as IoError.
        assert.equal(outcome.code, -7, JSON.stringify(outcome));
        return `push service unavailable: ${outcome.message}`;
      }
      assert.match(outcome.token, /^https:\/\//);
      assert.ok(outcome.p256dh && outcome.auth);
      assert.equal(await evalJs(page, `host.currentPushRegistration().token`), outcome.token);
      assert.ok(await evalJs(page, `nv.events.some(([k, v]) => k === 'pushTokenChanged' && v.token === ${JSON.stringify(outcome.token)})`));
      await evalJs(page, `host.unregisterPush().then(() => true)`);
      assert.equal(await evalJs(page, `host.currentPushRegistration()`), null);
      return `subscribed at ${new URL(outcome.token).host}, then unsubscribed`;
    });

    if (screenshotPath) {
      // The cold-launch step reloads the page, so the table is rendered once at the end.
      for (const r of results) await evalJs(page, `nv.row(${JSON.stringify(r.label)}, ${JSON.stringify(r.ok ? r.detail || 'ok' : r.detail)}, ${r.ok})`);
      const shot = await page.send('Page.captureScreenshot', { format: 'png' });
      fs.writeFileSync(screenshotPath, Buffer.from(shot.data, 'base64'));
      console.log(`screenshot: ${screenshotPath}`);
    }
  } finally {
    sw?.close();
    page?.close();
    browser?.close();
    await stopChrome(chrome);
    server.close();
  }
  if (pageErrors.length) console.log(`page exceptions:\n  ${pageErrors.join('\n  ')}`);
  const failed = results.filter((r) => !r.ok);
  console.log(`\n${results.length - failed.length}/${results.length} passed`);
  process.exit(failed.length || pageErrors.length ? 1 : 0);
}

function request(id, overrides = {}) {
  return {
    id,
    title: 'Build done',
    body: 'All tests passed',
    subtitle: 'CI',
    tag: null,
    urgency: 1,
    silent: true,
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

function action(id, label, foreground = true, kind = 0) {
  return { id, label, kind, destructive: false, foreground, inputPlaceholder: null, submitLabel: null };
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
