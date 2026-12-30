import assert from 'node:assert/strict';
import { test } from 'node:test';
import { browser, replaceBrowserProperty, worker } from './test/browser.mjs';
import { TransferStateCode } from './transfer.js';

for (const valid of [true, false]) {
  test('the worker retains records until the page finishes ' + (valid ? 'reading' : 'rejecting') + ' the response', { timeout: 2000 }, async () => {
    const success = worker();
    const response = Promise.withResolvers();
    const chrome = browser(() => ({ answer: () => response.promise }));
    const { manager, info, download } = chrome.page();
    await manager.waitForTransfer(download('archive'));
    const [reg] = chrome.opened;
    let released = false;
    const lifetime = success(reg).then(() => { released = true; });
    reg.emit(7, 'success');
    await new Promise(setImmediate);
    assert.equal(released, false);
    response.resolve(new Response('content', { status: valid ? 200 : 404 }));
    await manager.waitForTransfer('archive');
    assert.equal(info('archive').state, valid ? TransferStateCode.Completed : TransferStateCode.Failed);
    await lifetime;
    assert.equal(released, true);
  });
}

const webLocks = { skip: !navigator.locks, timeout: 2000 };

test('success waits for both readers, even if a restored page has not read its record yet', webLocks, async () => {
  const delayed = Promise.withResolvers();
  let readers = 0;
  const chrome = browser(() => ({ answer: () => ++readers === 1 ? new Response('fast') : delayed.promise }));
  const first = chrome.page();
  await first.manager.waitForTransfer(first.download('two'));
  const second = chrome.page();
  await second.manager.syncBackgroundTransfers(1n);
  const [reg] = chrome.opened;
  let released = false;
  const lifetime = worker()(reg).then(() => { released = true; });
  reg.emit(7, 'success');
  await first.manager.waitForTransfer('two');
  await new Promise(setImmediate);
  await new Promise(setImmediate);
  assert.equal(first.info('two').state, TransferStateCode.Completed);
  assert.equal(released, false, 'the first reader cannot release the second reader’s records');
  delayed.resolve(new Response('slow'));
  await lifetime;
  assert.equal(second.info('two').state, TransferStateCode.Completed);
});

test('a cold worker finishes without a timer when the page has already read its response', webLocks, async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  t.after(() => t.mock.timers.tick(5000));
  const chrome = browser();
  const { manager, download } = chrome.page();
  await manager.waitForTransfer(download('cold'));
  chrome.opened[0].emit(7, 'success');
  await manager.waitForTransfer('cold');
  let released = false;
  const lifetime = worker()(chrome.opened[0]).then(() => { released = true; });
  await new Promise(setImmediate);
  assert.equal(released, true);
  await lifetime;
});

test('the worker ignores other registrations and stops waiting for a stalled reader at five seconds', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const success = worker();
  assert.equal(success({ id: 'foreign' }), undefined);
  const chrome = browser();
  const { manager, download } = chrome.page();
  await manager.waitForTransfer(download('absent'));
  let released = false;
  const lifetime = success(chrome.opened[0]).then(() => { released = true; });
  t.mock.timers.tick(4999);
  await new Promise(setImmediate);
  assert.equal(released, false);
  t.mock.timers.tick(1);
  await lifetime;
  assert.equal(released, true);
  manager.cancelTransfer('absent');
});

for (const name of ['missing', 'SecurityError', 'NotSupportedError']) {
  test('the worker still retains the response with ' + name + ' Web Locks', { timeout: 2000 }, async (t) => {
    replaceBrowserProperty(t, 'locks', () => name === 'missing' ? undefined : {
      async request() { throw new DOMException('blocked', name); },
    });
    const chrome = browser();
    const { manager, info, download } = chrome.page();
    await manager.waitForTransfer(download('fallback'));
    const [reg] = chrome.opened;
    let released = false;
    const lifetime = worker()(reg).then(() => { released = true; });
    await new Promise(setImmediate);
    assert.equal(released, false);
    reg.emit(7, 'success');
    await manager.waitForTransfer('fallback');
    await lifetime;
    assert.equal(info('fallback').state, TransferStateCode.Completed);
  });
}

test('a page without BroadcastChannel can read the response and the worker still releases it', async (t) => {
  replaceBrowserProperty(t, 'locks', () => undefined);
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const original = globalThis.BroadcastChannel;
  t.after(() => { globalThis.BroadcastChannel = original; });
  globalThis.BroadcastChannel = undefined;
  const chrome = browser();
  const { manager, info, download } = chrome.page();
  await manager.waitForTransfer(download('offline'));
  const [reg] = chrome.opened;
  const held = worker()(reg);
  reg.emit(7, 'success');
  await manager.waitForTransfer('offline');
  assert.equal(info('offline').state, TransferStateCode.Completed);
  t.mock.timers.tick(5000);
  await held;
});
