import assert from 'node:assert/strict';
import { test } from 'node:test';
import { browser, registration, worker } from './test/browser.mjs';
import { encodeFetchId } from './plan.js';
import { TransferStateCode } from './transfer.js';
import { HttpStatus } from './transport.js';

const { Cancelled, Failed, Running } = TransferStateCode;
const url = 'https://a.test/file';
const mode = { tag: 'Background', value: {} };
const upload = { transferId: 'original', url, mode, body: { tag: 'Bytes', value: new Uint8Array([1]) } };
const key = encodeFetchId('app', { ...upload, isUpload: true, destPath: null, expectedSha256: null });
const turn = () => new Promise(setImmediate);

async function assertReleased(id) {
  if (!navigator.locks) return;
  const { held, pending } = await navigator.locks.query();
  assert.deepEqual([...held, ...pending].filter(lock => lock.name.includes(id)), []);
}

for (const outcome of ['abort', 'fetch-error', 'bad-status', 'missing worker', 'stalled match']) {
  test('a retired handle settles and releases its reader on ' + outcome, { timeout: 2500 }, async (t) => {
    const chrome = browser();
    const stale = registration(key, { answer: () =>
      outcome === 'bad-status' ? new Response('error', { status: 500 }) : new Promise(() => {}) });
    if (outcome === 'stalled match') stale.matchAll = () => new Promise(() => {});
    chrome.regs.set(key, stale);
    const dispatch = worker();
    let lifetime;
    chrome.backgroundFetch.get = async () => {
      if (!chrome.regs.delete(key)) return;
      if (outcome === 'abort' || outcome === 'fetch-error' || outcome === 'bad-status') {
        lifetime = dispatch({ id: key, failureReason: outcome === 'abort' ? 'aborted' : outcome },
          outcome === 'abort' ? 'abort' : 'fail');
      }
      return stale;
    };
    const { manager, info, states } = chrome.page();
    t.after(() => manager.cancelSession(1n));
    await manager.syncBackgroundTransfers(1n);
    await manager.waitForTransfer('original');
    await lifetime;
    assert.deepEqual(states.map(s => s.state), [Running, outcome === 'abort' ? Cancelled : Failed]);
    if (outcome === 'bad-status') {
      assert.equal(info('original').statusCode, 500);
      assert.equal(info('original').errorMessage, 'HTTP 500');
    }
    if (outcome === 'fetch-error') assert.equal(info('original').errorMessage, 'fetch-error');
    await assertReleased(key);
  });
}

test('a successful POST can take longer than a retired handle to deliver response metadata', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const ready = Promise.withResolvers();
  const chrome = browser(() => ({ answer: () => ready.promise }));
  const { manager, info, states } = chrome.page();
  t.after(() => manager.cancelAll());
  const id = manager.startUpload(1n, upload);
  await manager.waitForTransfer(id);
  chrome.opened[0].emit(7, 'success');
  await turn();
  t.mock.timers.tick(1_100);
  ready.resolve(new Response('saved', { status: 201 }));
  await manager.waitForTransfer(id);
  assert.deepEqual(states.map(s => s.state), [TransferStateCode.Queued, Running, TransferStateCode.Completed]);
  assert.equal(info(id).statusCode, 201);
});

test('bad-status progress preserves the HTTP response status', async () => {
  const chrome = browser(() => ({ answer: () => new Response('unavailable', { status: 503 }) }));
  const { manager, info, download } = chrome.page();
  const id = download('http-error');
  await manager.waitForTransfer(id);
  chrome.opened[0].emit(0, 'failure', 'bad-status');
  await manager.waitForTransfer(id);
  assert.deepEqual([info(id).state, info(id).statusCode, info(id).errorMessage], [Failed, 503, 'HTTP 503']);
});

test('a rejected post-attachment recheck leaves a healthy upload reporting progress and cancellable', async () => {
  const chrome = browser();
  const { fetch } = chrome.backgroundFetch;
  chrome.backgroundFetch.fetch = async (...args) => {
    const reg = await fetch(...args);
    chrome.backgroundFetch.get = async () => { throw new Error('transient failure'); };
    return reg;
  };
  const { manager, info } = chrome.page();
  const id = manager.startUpload(1n, upload);
  await manager.waitForTransfer(id);
  const [reg] = chrome.opened;
  reg.uploaded = 5;
  reg.emit(0);
  assert.deepEqual([info(id).state, info(id).bytesTransferred], [Running, 5n]);
  manager.cancelTransfer(id);
  assert.equal(reg.aborted, true);
  assert.equal(info(id).state, Cancelled);
});

for (const outcome of ['active', 'vanished', 'worker abort', 'cancel']) {
  test('a transient recheck failure still follows an upload through ' + outcome, { timeout: 2500 }, async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] });
    const chrome = browser();
    const reg = registration(key, { answer: () => outcome === 'active' ? new Response() : new Promise(() => {}) });
    chrome.regs.set(key, reg);
    let lookups = 0;
    chrome.backgroundFetch.get = async (id) => {
      if (++lookups === 2) throw new Error('registration store temporarily unavailable');
      return chrome.regs.get(id);
    };
    const { manager, info, states } = chrome.page();
    t.after(() => manager.cancelAll());
    const id = upload.transferId;
    await manager.syncBackgroundTransfers(1n);
    assert.equal(info(id).state, Running);
    if (outcome === 'worker abort') {
      chrome.regs.delete(key);
      // The worker is the only signal while the retry clock is stopped.
      await worker()(reg, 'abort');
    } else if (outcome === 'cancel') {
      manager.cancelTransfer(id);
    } else if (outcome === 'vanished') {
      chrome.regs.delete(key);
    }
    t.mock.timers.tick(1000);
    await turn();
    if (outcome === 'active') {
      assert.equal(info(id).state, Running);
      reg.emit(7, 'success');
    }
    t.mock.timers.tick(1000);
    await turn();
    const final = outcome === 'active' ? TransferStateCode.Completed : outcome === 'vanished' ? Failed : Cancelled;
    assert.deepEqual(states.map(s => s.state), [Running, final]);
    assert.equal(lookups, outcome === 'active' || outcome === 'vanished' ? 3 : 2);
    await manager.waitForTransfer(id);
    await assertReleased(key);
  });
}

async function stalledRestore(t, download = false, onOpen) {
  const chrome = browser();
  const first = chrome.page();
  const id = download ? first.download('original') : first.manager.startUpload(1n, upload);
  await first.manager.waitForTransfer(id);
  chrome.closePages();
  t.after(() => first.manager.cancelSession(1n));
  const [original] = chrome.opened;
  const gate = Promise.withResolvers();
  t.after(gate.resolve);
  const entered = Promise.withResolvers();
  const { getIds } = chrome.backgroundFetch;
  chrome.backgroundFetch.getIds = async () => {
    chrome.backgroundFetch.getIds = getIds;
    const ids = await getIds();
    entered.resolve();
    await gate.promise;
    return ids;
  };
  const page = chrome.page();
  onOpen?.(page, id);
  t.after(() => page.manager.cancelAll());
  await entered.promise;
  return { ...page, chrome, original, id, release: gate.resolve };
}

for (const action of ['finished', 'closed', 'cancelled then closed']) {
  test('an upload can restart when its prior registration or session has ' + action, async (t) => {
    const { manager, original, id, chrome, release } = await stalledRestore(t);
    manager.startUpload(1n, upload);
    if (action !== 'closed') manager.cancelTransfer(id);
    const reopen = action !== 'finished';
    if (reopen) {
      manager.cancelSession(1n);
      manager.openSession(2n, { backgroundId: 'app', omitCredentials: false });
    } else original.emit(7, 'success');
    manager.startUpload(reopen ? 2n : 1n, {
      ...upload, url: url + '/new', body: { tag: 'Bytes', value: new TextEncoder().encode('v2') },
    });
    if (!reopen) release();
    await turn();
    assert.equal(chrome.calls.length, 2, JSON.stringify(manager.listTransfers(reopen ? 2n : 1n).map(t => t.errorMessage)));
    assert.equal(original.aborted, reopen);
    release();
    await manager.waitForTransfer(id);
    await turn();
    assert.equal(await chrome.calls[1].requests[0].text(), 'v2');
    assert.equal(chrome.opened[1].aborted, false);
    assert.equal(manager.listTransfers(reopen ? 2n : 1n)[0].state, Running);
  });
}

test('explicit cancellation after a conflicting deadline still reaches the original registration', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const { manager, info, original, id, chrome, release } = await stalledRestore(t);
  const conflict = { ...upload, url: url + '/other' };
  manager.startUpload(1n, { ...conflict, timeoutMs: 300 });
  t.mock.timers.tick(300);
  await manager.waitForTransfer(id);
  assert.equal(info(id).errorMessage, 'timeout');
  assert.equal(original.aborted, false);
  manager.startUpload(1n, conflict);
  manager.cancelTransfer(id);
  release();
  await turn();
  assert.equal(original.aborted, true);
  assert.equal(info(id).state, Cancelled);
  assert.equal(chrome.calls.length, 1);
});

for (const restart of [mode, { tag: 'Foreground' }]) {
  test('a ' + restart.tag + ' restart rejects pause and cancels the browser download during restore', async (t) => {
    const { manager, download, info, original, id, chrome, release } = await stalledRestore(t, true);
    download(id, { mode: restart });
    await assert.rejects(manager.pauseTransfer(id), { code: HttpStatus.Unsupported });
    assert.equal(info(id).state, TransferStateCode.Queued);
    manager.cancelTransfer(id);
    release();
    await manager.waitForTransfer(id);
    await turn();
    assert.equal(original.aborted, true);
    assert.equal(info(id).state, Cancelled);
    assert.equal(chrome.regs.size, 0);
    assert.equal(chrome.calls.length, 1);
  });
}

test('a late opening snapshot cannot invalidate an already issued pause token', async (t) => {
  const chrome = browser();
  const id = 'file';
  const reg = registration(encodeFetchId('app', {
    transferId: id, url, isUpload: false, destPath: id + '.bin', expectedSha256: null,
  }));
  chrome.regs.set(reg.id, reg);
  const gate = Promise.withResolvers();
  const { manager, download, info } = chrome.page({}, { serviceWorker: { getRegistration: () => gate.promise } });
  t.after(() => manager.cancelAll());
  // A timed download can pause in the page while worker discovery is still blocked.
  download(id, { timeoutMs: 300 });
  const token = await manager.pauseTransfer(id);
  assert.ok(token);
  gate.resolve({ active: {}, backgroundFetch: chrome.backgroundFetch });
  await manager.syncBackgroundTransfers(1n);
  assert.equal(info(id).state, TransferStateCode.Paused);
  assert.deepEqual(await manager.pauseTransfer(id), token);
  manager.cancelTransfer(id);
  await turn();
  assert.equal(reg.aborted, true);
  assert.equal(chrome.calls.length, 0);
});

test('a cancel on the timed-out ID upgrades pending cleanup without reopening the request', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const { manager, info, original, id, release } = await stalledRestore(t);
  manager.startUpload(1n, { ...upload, url: url + '/other', timeoutMs: 300 });
  t.mock.timers.tick(300);
  await manager.waitForTransfer(id);
  manager.cancelTransfer(id);
  release();
  await turn();
  assert.equal(original.aborted, true);
  assert.equal(info(id).errorMessage, 'timeout');
});

test('cancel still reaches the conflicting POST after deadline cleanup has finished', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const { manager, info, original, id, chrome, release } = await stalledRestore(t);
  manager.startUpload(1n, { ...upload, url: url + '/other', timeoutMs: 5 });
  t.mock.timers.tick(5);
  await manager.waitForTransfer(id);
  release();
  await manager.syncBackgroundTransfers(1n);
  await turn();
  t.mock.timers.tick(300);
  assert.equal(info(id).errorMessage, 'timeout');
  assert.equal(chrome.regs.get(key), original);
  manager.cancelTransfer(id);
  await turn();
  assert.equal(original.aborted, true);
  assert.equal(chrome.regs.size, 0);
  assert.equal(chrome.calls.length, 1);
  assert.equal(info(id).errorMessage, 'timeout');
});

for (const early of [false, true]) {
  test('a timed restart before ' + (early ? 'store discovery' : 'the opening list returns') + ' cannot pause Chrome', async (t) => {
    const start = ({ download }, id) => download(id, { timeoutMs: 300 });
    const page = await stalledRestore(t, true, early ? start : undefined);
    const { manager, original, id, release } = page;
    if (!early) start(page, id);
    await assert.rejects(manager.pauseTransfer(id), { code: HttpStatus.Unsupported });
    manager.cancelTransfer(id);
    release();
    await turn();
    assert.equal(original.aborted, true);
  });
}

test('reopening with the same session number and settings still retires the closed restore', async (t) => {
  const { manager, original, id, chrome, release } = await stalledRestore(t);
  const settings = manager.sessions.get(1n);
  manager.startUpload(1n, upload);
  manager.cancelSession(1n);
  manager.openSession(1n, settings);
  manager.startUpload(1n, { ...upload, url: url + '/new' });
  await turn();
  assert.equal(original.aborted, true);
  assert.equal(chrome.calls.length, 2);
  release();
  await manager.waitForTransfer(id);
  assert.equal(chrome.opened[1].aborted, false);
});

test('a late abort progress event can still resolve a stalled probe without a worker', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const chrome = browser();
  const entered = Promise.withResolvers();
  const reg = registration(key, { answer: () => { entered.resolve(); return new Promise(() => {}); } });
  chrome.regs.set(key, reg);
  chrome.backgroundFetch.get = async () => chrome.regs.delete(key) ? reg : undefined;
  const { manager, info } = chrome.page();
  t.after(() => manager.cancelSession(1n));
  await entered.promise;
  reg.emit(0, 'failure', 'aborted');
  await turn();
  assert.equal(info('original').state, Cancelled);
  await manager.waitForTransfer('original');
});

test('an abort reported after a rejected responseReady takes precedence over the missing record', async () => {
  const chrome = browser();
  const entered = Promise.withResolvers();
  const reg = registration(key, { answer: () => {
    entered.resolve();
    return Promise.reject(new TypeError('no response'));
  } });
  chrome.regs.set(key, reg);
  chrome.backgroundFetch.get = async () => chrome.regs.delete(key) ? reg : undefined;
  const { manager, info } = chrome.page();
  await entered.promise;
  await turn();
  const held = worker()(reg, 'abort');
  await manager.waitForTransfer('original');
  assert.equal(info('original').state, Cancelled);
  await held;
});

test('retirement without cancellation never authorizes a duplicate POST', async (t) => {
  const { manager, original, id, chrome, info, release } = await stalledRestore(t);
  manager.startUpload(1n, upload);
  original.emit(7, 'success');
  release();
  await manager.waitForTransfer(id);
  assert.equal(info(id).state, Failed);
  assert.equal(chrome.calls.length, 1);
});
