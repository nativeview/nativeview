import assert from 'node:assert/strict';
import { test } from 'node:test';

import { encodeFetchId } from './plan.js';
import { HttpStatus } from './fetch.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { browser, registration, worker } from './test/browser.mjs';
import { TransferStateCode } from './transfer.js';

const ENC = new TextEncoder();
const DEC = new TextDecoder();
const url = 'https://a.test/file';
const { Cancelled, Completed, Failed, Queued, Running } = TransferStateCode;
const background = (value = {}) => ({ tag: 'Background', value });
const settled = () => new Promise(setImmediate);
const sha256 = async (text) => new Uint8Array(await crypto.subtle.digest('SHA-256', ENC.encode(text)));

/** A response that records whether its body was read or discarded. */
function response(overrides = {}) {
  const seen = { discarded: 0, read: 0 };
  return {
    seen,
    ok: true,
    status: 200,
    type: 'basic',
    redirected: false,
    url,
    body: { cancel: async () => { seen.discarded += 1; } },
    arrayBuffer: async () => { seen.read += 1; return ENC.encode('content').buffer; },
    ...overrides,
  };
}

for (const stop of ['cancel', 'close', 'failure', 'success']) {
  test('the page protects a response before submission resolves and releases it on ' + stop,
    { skip: !navigator.locks, timeout: 2000 }, async () => {
      const chrome = slowBrowser();
      const { manager, download } = chrome.page();
      const success = worker();
      let lifetime;
      let released = false;
      const entered = Promise.withResolvers();
      const { fetch } = chrome.backgroundFetch;
      chrome.backgroundFetch.fetch = (id, ...args) => {
        lifetime = success({ id }).then(() => { released = true; });
        entered.resolve();
        return fetch(id, ...args);
      };
      const id = download(stop);
      await entered.promise;
      await settled();
      assert.equal(released, false);
      chrome.register();
      await manager.waitForTransfer(id);
      if (stop === 'cancel') manager.cancelTransfer(id);
      else if (stop === 'close') manager.cancelSession(1n);
      else chrome.opened[0].emit(7, stop);
      await manager.waitForTransfer(id);
      await lifetime;
      assert.equal(released, true);
    });
}

test('a background download reports throttled progress and hands over its content', async () => {
  let now = 1_000;
  const chrome = browser(() => ({ total: 300_000 }));
  const { manager, states, progress, info, download } = chrome.page({}, { nowFn: () => now });
  assert.equal(download('dl', { mode: background({ notificationTitle: 'Archive' }) }), 'dl');
  await manager.waitForTransfer('dl');
  assert.equal(manager.hasBackgroundFetch(), true);
  assert.equal(chrome.calls[0].init.title, 'Archive');
  // Ask for redirects to fail even though Chrome ignores this setting.
  assert.equal(chrome.calls[0].requests[0].redirect, 'error');

  const [reg] = chrome.opened;
  reg.emit(1_000);
  assert.equal(progress.length, 1);
  now += 10;
  reg.emit(2_000);
  assert.equal(progress.length, 1, 'a small step soon after the last one is held back');
  now += 10;
  reg.emit(2_000 + NvHttpPolicy.progressMinBytesDelta);
  assert.equal(progress.length, 2);
  now += NvHttpPolicy.progressMinIntervalMs;
  reg.emit(2_100 + NvHttpPolicy.progressMinBytesDelta);
  assert.equal(progress.length, 3);
  reg.emit(300_000, 'success');
  assert.equal(progress.at(-1).bytesTransferred, 300_000n);
  await manager.waitForTransfer('dl');
  assert.equal(info('dl').state, Completed);
  assert.equal(DEC.decode(manager.getDownloadedBytes('dl')), 'content');
  assert.deepEqual(states.map((s) => s.state), [Queued, Running, Completed]);
});

test('background downloads are checked like others and forgotten when acknowledged', async () => {
  const chrome = browser((n) => (n === 2 ? { answer: () => new Response('no', { status: 404 }) } : {}));
  const { manager, info, download } = chrome.page();
  assert.throws(() => manager.openSession(2n, { omitCredentials: false, backgroundId: 'app' }), { code: HttpStatus.InvalidArg });
  for (const [id, expectedSha256] of [['good', null], ['changed', new Uint8Array(32)], ['missing', null], ['proven', await sha256('content')]]) {
    download(id, { expectedSha256 });
    await manager.waitForTransfer(id);
    chrome.opened.at(-1).emit(7, 'success');
    await manager.waitForTransfer(id);
  }
  assert.deepEqual(['good', 'changed', 'missing', 'proven'].map((id) => info(id).state), [Completed, Failed, Failed, Completed]);
  assert.equal(info('missing').statusCode, 404);
  manager.ackBackgroundSession('app');
  assert.deepEqual(manager.listTransfers(1n), []);
  assert.throws(() => manager.ackBackgroundSession('unknown'), { code: HttpStatus.NotFound });
});

test('a reloaded page finds its transfers with everything that was asked of them', async () => {
  const chrome = browser((n) => ({ downloaded: n === 0 ? 3 : 0 }));
  const first = chrome.page();
  first.download('running', { destPath: 'maps/a.bin' });
  first.download('verified', { expectedSha256: await sha256('content') });
  first.download('tampered', { expectedSha256: await sha256('something else') });
  first.manager.startUpload(1n, { transferId: 'sent', url, body: { tag: 'Bytes', value: ENC.encode('x') }, mode: background() });
  for (const id of ['running', 'verified', 'tampered', 'sent']) await first.manager.waitForTransfer(id);
  // Not ours: another background session, one with a similar name, and fetches of the app itself.
  const record = { transferId: 'foreign', url, isUpload: false, destPath: 'x', expectedSha256: null };
  const damaged = [
    [], ['x'], ['x', url, false, 'f'], ['x', url, false, 'f', [1, 2]], ['x', url, false, 'f', Array(32).fill('1')],
    ['x', url, false, 'f', Array(32).fill(256)], ['x', url, false, 7, null], ['x', url, 0, 'f', null], ['x', null, false, 'f', null],
    [1, url, false, 'f', null],
  ].map((parts) => JSON.stringify(['app', ...parts]));
  for (const id of [encodeFetchId('other', record), encodeFetchId('app2', record), 'app', 'app\u001fold', '{}', 'null', ...damaged]) {
    chrome.regs.set(id, registration(id, { result: 'success' }));
  }

  chrome.closePages();
  const { manager, info } = chrome.page();
  await manager.syncBackgroundTransfers(1n);
  assert.deepEqual(manager.listTransfers(1n).map((t) => t.transferId), ['running', 'verified', 'tampered', 'sent']);
  assert.deepEqual(info('running'), {
    transferId: 'running', sessionId: 1n, url, isUpload: false, state: Running, bytesTransferred: 3n, totalBytes: 7n,
    destPath: 'maps/a.bin', statusCode: null, errorMessage: null,
  });
  assert.deepEqual([info('sent').isUpload, info('sent').destPath], [true, null]);

  for (const reg of chrome.opened.slice(1)) reg.emit(7, 'success');
  for (const id of ['verified', 'tampered', 'sent']) await manager.waitForTransfer(id);
  assert.equal(info('verified').state, Completed);
  assert.equal(info('tampered').state, Failed, 'the checksum survives the reload');
  assert.match(info('tampered').errorMessage, /SHA-256/);
  assert.equal(manager.getDownloadedBytes('tampered'), null);
  assert.equal(info('sent').state, Completed);
  assert.equal(manager.getDownloadedBytes('sent'), null, 'the answer to an upload is not a download');

  await assert.rejects(manager.pauseTransfer('running'), { code: HttpStatus.Unsupported });
  manager.cancelTransfer('running');
  assert.equal(chrome.opened[0].aborted, true);
  assert.equal(info('running').state, Cancelled);
});

async function pendingReport(chrome) {
  const request = { transferId: 'report-42', url, method: 'POST', body: { tag: 'Bytes', value: ENC.encode('report') }, mode: background() };
  const first = chrome.page();
  await first.manager.waitForTransfer(first.manager.startUpload(1n, request));
  chrome.closePages();
  const page = watchRequests(chrome);
  assert.deepEqual(page.manager.listTransfers(1n), []);
  return { ...page, request, original: chrome.opened[0] };
}

test('restarting a caller ID during restore follows the original upload without replaying it', async () => {
  const chrome = browser();
  const { manager, request, info, sent, original } = await pendingReport(chrome);
  const id = manager.startUpload(1n, request);
  await manager.waitForTransfer(id);
  assert.deepEqual(sent, []);
  assert.equal(chrome.calls.length, 1);
  assert.equal(info(id).state, Running);
  original.emit(7, 'success');
  await manager.waitForTransfer(id);
  assert.equal(info(id).state, Completed);
});

test('immediate cancellation during restore reaches the original registration', async () => {
  const chrome = browser();
  const { manager, request, info, sent, original } = await pendingReport(chrome);
  const id = manager.startUpload(1n, request);
  manager.cancelTransfer(id);
  await manager.waitForTransfer(id);
  assert.equal(original.aborted, true);
  assert.equal(info(id).state, Cancelled);
  assert.equal(chrome.calls.length, 1);
  assert.deepEqual(sent, []);
});

test('explicit cancellation of a conflicting restart aborts the caller’s original upload', async () => {
  const chrome = browser();
  const { manager, request, info, sent, original } = await pendingReport(chrome);
  const id = manager.startUpload(1n, { ...request, url: url + '/new' });
  manager.cancelTransfer(id);
  await manager.waitForTransfer(id);
  await settled();
  assert.equal(original.aborted, true);
  assert.equal(info(id).state, Cancelled);
  assert.equal(chrome.calls.length, 1);
  assert.deepEqual(sent, []);
});

test('a conflicting restart fails and leaves the original transfer visible and cancellable', async () => {
  for (const change of [{ url: url + '/elsewhere' }, { method: 'PUT' }, { mode: { tag: 'Foreground' }, url: url + '/page' }]) {
    const chrome = browser();
    const { manager, request, info, states, sent, original } = await pendingReport(chrome);
    const id = manager.startUpload(1n, { ...request, ...change });
    await manager.waitForTransfer(id);
    assert.deepEqual(sent, []);
    assert.equal(chrome.calls.length, 1);
    assert.match(states.find((s) => s.state === Failed)?.errorMessage ?? '', /already exists/);
    assert.deepEqual([info(id).url, info(id).state], [url, Running]);
    manager.cancelTransfer(id);
    assert.equal(original.aborted, true);
  }
});

function watchRequests(chrome) {
  const sent = [];
  const fetchImpl = async (target) => { sent.push(target); return new Response('duplicate'); };
  return { ...chrome.page({}, { fetchImpl }), sent };
}

test('a rejected registration checks for another page winning the same transfer ID', async () => {
  for (const target of [url, url + '/different']) {
    const chrome = browser();
    const { manager, info, download, sent } = watchRequests(chrome);
    const id = encodeFetchId('app', { transferId: 'other', url: target, isUpload: false, destPath: 'other.bin', expectedSha256: null });
    const original = registration(id);
    chrome.backgroundFetch.fetch = async () => {
      chrome.regs.set(id, original);
      throw new TypeError('registration refused');
    };
    download('other');
    await manager.waitForTransfer('other');
    assert.deepEqual(sent, []);
    assert.equal(info('other').url, target);
    manager.cancelTransfer('other');
    assert.equal(original.aborted, true);
  }
});

test('a failed registration lookup cannot authorize replay in the page', async () => {
  const chrome = browser();
  const { manager, info, download, sent } = watchRequests(chrome);
  chrome.backgroundFetch.fetch = async () => {
    chrome.backgroundFetch.get = async () => { throw new Error('registration store offline'); };
    throw new TypeError('registration refused');
  };
  download('uncertain');
  await manager.waitForTransfer('uncertain');
  assert.equal(info('uncertain').state, Failed);
  assert.match(info('uncertain').errorMessage, /store offline/);
  assert.deepEqual(sent, []);
});

test('automatic IDs keep restored downloads and uploads visible even while the next page is opening', async () => {
  for (const waitForRestore of [true, false]) {
    const chrome = browser();
    const start = async ({ manager, download }) => {
      const dl = download(null);
      const ul = manager.startUpload(1n, { transferId: null, url, body: { tag: 'Empty' }, mode: background() });
      await Promise.all([manager.waitForTransfer(dl), manager.waitForTransfer(ul)]);
      return [dl, ul];
    };
    const first = await start(chrome.page());
    chrome.closePages();
    const page = chrome.page();
    if (waitForRestore) await page.manager.syncBackgroundTransfers(1n);
    const second = await start(page);
    const all = await page.manager.syncBackgroundTransfers(1n);
    assert.equal(new Set([...first, ...second]).size, 4);
    assert.deepEqual(all.map((t) => t.transferId).sort(), [...first, ...second].sort());
  }
});

test('a stuck random source fails without looping or replacing an existing transfer', async (t) => {
  let words = 0;
  t.mock.method(crypto, 'getRandomValues', (out) => {
    if (++words > 100) throw new Error('random source exhausted by an unbounded retry');
    return out.fill(1n);
  });
  const chrome = browser();
  const { manager, download, info } = chrome.page();
  const first = download(null);
  assert.throws(() => download(null), { code: HttpStatus.IoError, message: /unique transfer ID/ });
  await manager.waitForTransfer(first);
  assert.equal(info(first).state, Running);
  assert.equal(chrome.calls.length, 1);
});

test('IDs keep sessions and transfers apart whatever characters they contain', async () => {
  const chrome = browser();
  const names = ['a', 'a\u001fb', 'a","b', '\u{1f5fa}', '["x"]'];
  for (const [n, backgroundId] of names.entries()) {
    const page = chrome.page({ backgroundId });
    page.download(names[names.length - 1 - n]);
    await page.manager.waitForTransfer(names[names.length - 1 - n]);
  }
  for (const [n, backgroundId] of names.entries()) {
    const { manager } = chrome.page({ backgroundId });
    const found = await manager.syncBackgroundTransfers(1n);
    assert.deepEqual(found.map((t) => t.transferId), [names[names.length - 1 - n]]);
  }
});

test('the browser never gets a request whose headers must not reach the target of a redirect', async () => {
  // Chrome follows redirects of a background fetch despite `redirect: 'error'`, with all headers.
  for (const name of ['Authorization', 'If-Match', 'range', 'X-Own']) {
    const chrome = browser();
    const seen = [];
    const fetchImpl = async (_url, init) => { seen.push(init.headers.get(name)); return new Response('content'); };
    const { manager, info, download } = chrome.page({}, { fetchImpl });
    download('dl', { headers: [{ name, value: '1' }] });
    await manager.waitForTransfer('dl');
    const handedOver = name === 'X-Own';
    assert.equal(chrome.calls.length, handedOver ? 1 : 0, name);
    assert.equal(info('dl').state, handedOver ? Running : Completed, name);
    // A foreground download asks for the ranges that it needs itself.
    assert.deepEqual(seen, handedOver ? [] : [name === 'range' ? null : '1'], name);

    manager.startUpload(1n, { transferId: 'ul', url, headers: [{ name, value: '1' }], body: { tag: 'Empty' }, mode: background() });
    await manager.waitForTransfer('ul');
    assert.equal(chrome.calls.length, handedOver ? 2 : 0, name);
  }
});

test('a background transfer with a deadline times out in the page for both directions', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const chrome = browser();
  const fetchImpl = (_, { signal }) => new Promise((_, reject) => {
    signal.addEventListener('abort', () => reject(signal.reason), { once: true });
  });
  const { manager, info, download } = chrome.page({}, { fetchImpl });
  download('dl', { timeoutMs: 300 });
  manager.startUpload(1n, { transferId: 'ul', url, body: { tag: 'Empty' }, mode: background(), timeoutMs: 300 });
  t.mock.timers.tick(150); // The browser is still looking up the registration.
  await settled();
  t.mock.timers.tick(149);
  assert.deepEqual([info('dl').state, info('ul').state], [Running, Running]);
  t.mock.timers.tick(1);
  await settled();
  assert.deepEqual([info('dl').state, info('ul').state], [Failed, Failed]);
  for (const id of ['dl', 'ul']) {
    await manager.waitForTransfer(id);
    assert.deepEqual([info(id).state, info(id).errorMessage], [Failed, 'timeout']);
  }
  assert.equal(chrome.calls.length, 0);
});

test('transfers with a scheme or redirect rule stay in the page', async () => {
  for (const settings of [
    { schemePolicy: 'HttpsOnly' },
    { schemePolicy: 'HttpsOrLoopbackHttp' },
    { redirectPolicy: { tag: 'Manual' } },
    { redirectPolicy: { tag: 'Follow', maxHops: 0 } },
    { redirectPolicy: { tag: 'Follow', maxHops: 2 } },
  ]) {
    const chrome = browser();
    const seen = [];
    const fetchImpl = async (_url, init) => {
      seen.push([init.method, init.redirect, init.headers.get('x-api-key')]);
      return new Response('ok');
    };
    const { manager, info, download } = chrome.page(settings, { fetchImpl });
    const headers = [{ name: 'X-Api-Key', value: 'private' }];
    download('dl', { headers });
    manager.startUpload(1n, {
      transferId: 'ul', url, headers, body: { tag: 'Bytes', value: ENC.encode('data') }, mode: background(),
    });
    await Promise.all(['dl', 'ul'].map((id) => manager.waitForTransfer(id)));
    assert.equal(chrome.calls.length, 0, JSON.stringify(settings));
    assert.deepEqual(seen, [['GET', 'manual', 'private'], ['POST', 'manual', 'private']]);
    assert.deepEqual([info('dl').state, info('ul').state], [Completed, Completed]);
  }
});

test('a restricted session checks the response of each reattached background transfer', async () => {
  for (const [name, seen, state] of [
    ['the same URL', response(), Completed],
    ['the same URL in another spelling', response({ url: 'https://A.TEST:443/file' }), Completed],
    ['another URL', response({ url: 'https://evil.test/file' }), Failed],
    ['a downgrade', response({ url: 'http://a.test/file' }), Failed],
    ['a relative URL', response({ url: '/file' }), Failed],
    ['a redirect back to the same URL', response({ redirected: true }), Failed],
    ['a hidden redirect', response({ type: 'opaqueredirect', url: '' }), Failed],
    ['a hidden response', response({ type: 'opaque', url: '' }), Failed],
    ['a response without a URL', response({ url: '' }), Failed],
  ]) {
    const chrome = browser();
    const id = encodeFetchId('app', { transferId: 'dl', url, isUpload: false, destPath: 'f', expectedSha256: null });
    const reg = registration(id, { answer: () => seen });
    chrome.regs.set(id, reg);
    const { manager, info } = chrome.page({ schemePolicy: 'HttpsOnly' });
    await manager.syncBackgroundTransfers(1n);
    reg.emit(7, 'success');
    await manager.waitForTransfer('dl');
    assert.equal(info('dl').state, state, name);
    assert.deepEqual(seen.seen, state === Completed ? { read: 1, discarded: 0 } : { read: 0, discarded: 1 }, name);
  }
});

test('an unrestricted session still refuses redirects, but not a response without a URL', async () => {
  for (const [seen, state] of [
    [response({ url: '' }), Completed],
    [response({ redirected: true }), Failed],
    [response({ url: 'https://b.test/file' }), Failed],
    [response({ type: 'opaque', url: '' }), Failed],
    [response({ type: 'opaqueredirect', url: '' }), Failed],
  ]) {
    const chrome = browser(() => ({ answer: () => seen }));
    const { manager, info, download } = chrome.page();
    download('dl');
    await manager.waitForTransfer('dl');
    chrome.opened[0].emit(7, 'success');
    await manager.waitForTransfer('dl');
    assert.equal(info('dl').state, state);
  }
});

test('a transfer keeps the scheme policy it was attached with after its session is gone', async () => {
  // Request and response agree on http://, so nothing but the captured policy can object.
  const insecure = response({ url: 'http://a.test/file' });
  const chrome = browser();
  const id = encodeFetchId('app', { transferId: 'dl', url: 'http://a.test/file', isUpload: false, destPath: 'f', expectedSha256: null });
  chrome.regs.set(id, registration(id, { answer: () => insecure }));
  const { manager } = chrome.page({ schemePolicy: 'HttpsOnly' });
  await manager.syncBackgroundTransfers(1n);
  manager.sessions.delete(1n);
  assert.equal(manager.schemePolicy(1n), 'HttpAndHttps');
  chrome.regs.get(id).emit(7, 'success');
  await manager.waitForTransfer('dl');
  assert.equal(manager.transfers.get('dl').info.state, Failed);
  assert.deepEqual(insecure.seen, { read: 0, discarded: 1 });
});

/** A browser that registers a background fetch only once the test lets it. */
function slowBrowser() {
  const chrome = browser();
  const { promise: registered, resolve: register, reject: refuse } = Promise.withResolvers();
  const { fetch } = chrome.backgroundFetch;
  chrome.backgroundFetch.fetch = async (...args) => {
    await registered;
    return fetch(...args);
  };
  return { ...chrome, register, refuse };
}

test('a transfer cancelled while the browser registers it is aborted and stays cancelled', async () => {
  const chrome = slowBrowser();
  const { manager, states, info, download } = chrome.page();
  download('dl');
  await settled();
  manager.cancelTransfer('dl');
  chrome.register();
  await manager.waitForTransfer('dl');
  assert.equal(chrome.opened[0].aborted, true);
  assert.equal(info('dl').state, Cancelled);
  chrome.opened[0].emit(7, 'success');
  await manager.waitForTransfer('dl');
  assert.deepEqual(states.map((s) => s.state), [Queued, Cancelled]);
});

test('a transfer cancelled while its response arrives never reads it', async () => {
  const late = Promise.withResolvers();
  const seen = response();
  const chrome = browser(() => ({ answer: () => late.promise }));
  const { manager, states, download } = chrome.page();
  download('dl');
  await manager.waitForTransfer('dl');
  chrome.opened[0].emit(7, 'success');
  const settling = manager.waitForTransfer('dl');
  await settled();
  manager.cancelTransfer('dl');
  late.resolve(seen);
  await settling;
  assert.deepEqual(seen.seen, { read: 0, discarded: 1 });
  assert.equal(states.at(-1).state, Cancelled);
});

test('pausing while the browser registers the download says that it cannot be paused', async () => {
  const chrome = slowBrowser();
  const { manager, info, download } = chrome.page();
  download('dl');
  await settled();
  const pauses = [manager.pauseTransfer('dl'), manager.pauseTransfer('dl')];
  chrome.register();
  for (const pause of pauses) await assert.rejects(pause, { code: HttpStatus.Unsupported });
  assert.equal(manager.transfers.get('dl').pausing, false);
  assert.equal(info('dl').state, Running);
  chrome.opened[0].emit(7, 'success');
  await manager.waitForTransfer('dl');
  assert.equal(info('dl').state, Completed, 'the download goes on');
  assert.equal(await manager.pauseTransfer('dl'), null);
});

test('cancellation overtakes a pause while the browser is registering the download', async () => {
  const chrome = slowBrowser();
  const { manager, info, download } = chrome.page();
  const id = download('paused');
  await settled();
  const pause = manager.pauseTransfer(id);
  manager.cancelTransfer(id);
  chrome.register();
  assert.equal(await pause, null);
  assert.equal(info(id).state, Cancelled);
  assert.equal(chrome.opened[0].aborted, true);
});

test('a download that the browser refuses to register can be paused in the foreground', async () => {
  const chrome = slowBrowser();
  const fetchImpl = (_url, init) => new Promise((_, reject) => {
    if (init.signal.aborted) reject(init.signal.reason);
    init.signal.addEventListener('abort', () => reject(init.signal.reason));
  });
  const { manager, info, download } = chrome.page({}, { fetchImpl });
  download('dl');
  await settled();
  const pause = manager.pauseTransfer('dl');
  chrome.refuse(new TypeError('no permission'));
  assert.ok((await pause) instanceof Uint8Array);
  assert.equal(info('dl').state, TransferStateCode.Paused);
  assert.equal(manager.transfers.get('dl').pausing, false);
});

test('late events of an ended background fetch never touch the transfer that took over its ID', async () => {
  for (const [name, late] of [
    ['progress', (reg) => reg.emit(5)],
    ['success', (reg) => reg.emit(7, 'success')],
    ['an abort', (reg) => reg.emit(1, 'failure', 'aborted')],
    ['a failure', (reg) => reg.emit(1, 'failure', 'fetch-error')],
  ]) {
    const chrome = browser((n) => ({ answer: () => new Response(n === 0 ? 'old' : 'new') }));
    const { manager, states, progress, info, download } = chrome.page();
    download('same');
    await manager.waitForTransfer('same');
    manager.cancelTransfer('same');
    download('same', { destPath: 'replacement' });
    await manager.waitForTransfer('same');
    const before = [states.length, progress.length];

    late(chrome.opened[0]);
    await settled();
    assert.deepEqual([states.length, progress.length], before, name);
    assert.deepEqual([info('same').state, info('same').bytesTransferred], [Running, 0n], name);

    chrome.opened[1].emit(7, 'success');
    await manager.waitForTransfer('same');
    assert.equal(info('same').state, Completed, name);
    assert.equal(DEC.decode(manager.getDownloadedBytes('same')), 'new', name);
  }
});

test('a failed background fetch reports nothing more once its ID is used again', async () => {
  const chrome = browser();
  const { manager, info, progress, download } = chrome.page();
  for (const acknowledges of [false, true]) {
    const [n, before] = [chrome.opened.length, progress.length];
    download('again');
    await manager.waitForTransfer('again');
    chrome.opened[n].emit(0, 'failure', 'fetch-error');
    await settled();
    assert.equal(info('again').state, Failed);
    if (acknowledges) manager.ackBackgroundSession('app');
    download('again');
    await manager.waitForTransfer('again');
    chrome.opened[n].emit(5);
    chrome.opened[n].emit(7, 'success');
    await settled();
    assert.deepEqual([info('again').state, info('again').bytesTransferred, progress.length], [Running, 0n, before]);
    chrome.opened[n + 1].emit(0, 'failure', 'fetch-error');
    await settled();
  }
});

test('a response that was on its way when its transfer was replaced is dropped', async () => {
  const late = Promise.withResolvers();
  const old = response();
  const chrome = browser((n) => ({ answer: () => (n === 0 ? late.promise : new Response('new')) }));
  const { manager, info, download } = chrome.page();
  download('same');
  await manager.waitForTransfer('same');
  chrome.opened[0].emit(7, 'success');
  await settled();
  manager.cancelTransfer('same');
  download('same');
  await manager.waitForTransfer('same');
  late.resolve(old);
  await settled();
  assert.deepEqual(old.seen, { read: 0, discarded: 1 });
  assert.equal(info('same').state, Running);
});

test('cancelling a finished background transfer changes nothing', async () => {
  const chrome = browser();
  const { manager, states, info, download } = chrome.page();
  download('dl');
  await manager.waitForTransfer('dl');
  chrome.opened[0].emit(7, 'success');
  await manager.waitForTransfer('dl');
  manager.cancelTransfer('dl');
  assert.equal(info('dl').state, Completed);
  assert.equal(states.at(-1).state, Completed);
  assert.equal(DEC.decode(manager.getDownloadedBytes('dl')), 'content');
});

for (const stage of ['restore', 'claim', 'submit', 'concurrent progress']) {
  test('a registration that disappears before progress is observed settles exactly once during ' + stage, async () => {
    const chrome = browser();
    const id = encodeFetchId('app', { transferId: 'stale', url, isUpload: false, destPath: 'stale.bin', expectedSha256: null });
    const answer = response();
    const reg = registration(id, { answer: () => answer });
    let reads = 0;
    const match = reg.matchAll;
    reg.matchAll = () => { ++reads; return match(); };
    if (stage !== 'submit') chrome.regs.set(id, reg);
    chrome.backgroundFetch.fetch = async () => reg;
    chrome.backgroundFetch.get = async () => {
      if (chrome.regs.delete(id)) return reg;
      if (stage === 'concurrent progress') reg.emit(7, 'success');
      return stage === 'claim' ? null : undefined;
    };
    const { manager, download, info, states } = chrome.page();
    if (stage === 'claim' || stage === 'submit') await manager.waitForTransfer(download('stale'));
    else await manager.syncBackgroundTransfers(1n);
    await manager.waitForTransfer('stale');
    assert.equal(info('stale').state, Completed);
    assert.equal(DEC.decode(manager.getDownloadedBytes('stale')), 'content');
    reg.emit(7, 'success');
    assert.equal(reads, 1);
    assert.equal(states.filter((s) => s.state === Completed).length, 1);
  });
}
