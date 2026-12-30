import assert from 'node:assert/strict';
import { test } from 'node:test';
import { browser } from './test/browser.mjs';
import { TransferStateCode } from './transfer.js';
import { installBackgroundFetch } from './sw.js';

function worker() {
  const scope = new EventTarget();
  installBackgroundFetch(scope);
  return (registration) => {
    let lifetime;
    scope.dispatchEvent(Object.assign(new Event('backgroundfetchsuccess'), {
      registration,
      waitUntil(promise) { lifetime = promise; },
    }));
    return lifetime;
  };
}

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

test('the worker ignores other registrations and releases unclaimed records after five seconds', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const success = worker();
  assert.equal(success({ id: 'foreign' }), undefined);
  const chrome = browser();
  const { manager, download } = chrome.page();
  await manager.waitForTransfer(download('absent'));
  chrome.closePages();
  let released = false;
  const lifetime = success(chrome.opened[0]).then(() => { released = true; });
  t.mock.timers.tick(4999);
  await new Promise(setImmediate);
  assert.equal(released, false);
  t.mock.timers.tick(1);
  await lifetime;
  assert.equal(released, true);
});

test('a page without BroadcastChannel can read the response and the worker still releases it', async (t) => {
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
