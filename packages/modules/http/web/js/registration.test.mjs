import assert from 'node:assert/strict';
import { test } from 'node:test';
import { browser, registration } from './test/browser.mjs';
import { encodeFetchId } from './plan.js';
import { TransferStateCode, decodeResumeToken } from './transfer.js';

const { Cancelled, Completed, Failed, Paused, Queued, Running } = TransferStateCode;
const url = 'https://a.test/file';
const mode = { tag: 'Background', value: {} };
const upload = { transferId: 'ul', url, mode, body: { tag: 'Bytes', value: new Uint8Array([1]) } };

for (const reason of ['installing', 'blocked', 'unsupported']) {
  test(reason + ' service worker leaves both transfer modes in the page', async () => {
    const chrome = browser();
    const seen = [];
    const { manager, info, download } = chrome.page({}, {
      serviceWorker: {
        async getRegistration() {
          if (reason === 'installing') return { active: null, backgroundFetch: chrome.backgroundFetch };
          throw new DOMException('storage blocked', reason === 'blocked' ? 'SecurityError' : 'NotSupportedError');
        },
      },
      fetchImpl: async (_, init) => { seen.push(init.method); return new Response('ok'); },
    });
    const ids = [manager.startUpload(1n, upload), download('dl'), download('fg', { mode: { tag: 'Foreground' } })];
    await Promise.all(ids.map((id) => manager.waitForTransfer(id)));
    assert.deepEqual(ids.map((id) => info(id).state), [Completed, Completed, Completed]);
    assert.deepEqual(seen.sort(), ['GET', 'GET', 'POST']);
    assert.equal(manager.hasBackgroundFetch(), false);
    assert.equal(chrome.calls.length, 0);
  });
}

test('a refusal with no registration falls back once, including a second POST and an immediate restart', async () => {
  for (const error of [
    new DOMException('denied', 'NotAllowedError'), new DOMException('aborted', 'AbortError'),
    new TypeError('This origin does not have permission to start a fetch.'),
    new TypeError('There already is a registration for the given id'),
  ]) {
    const chrome = browser();
    const seen = [];
    const { manager, info } = chrome.page({}, {
      fetchImpl: async (_, init) => { seen.push(await new Response(init.body).text()); return new Response('ok'); },
    });
    await manager.waitForTransfer(manager.startUpload(1n, upload));
    chrome.backgroundFetch.fetch = async () => { throw error; };
    for (const transferId of ['second', 'ul']) {
      if (transferId === 'ul') manager.cancelTransfer(transferId);
      const body = { tag: 'Bytes', value: new TextEncoder().encode(transferId) };
      await manager.waitForTransfer(manager.startUpload(1n, { ...upload, transferId, body }));
      assert.equal(info(transferId).state, Completed, String(error));
    }
    assert.deepEqual(seen, ['second', 'ul']);
  }
});

for (const method of ['get', 'getIds']) {
  test('an unreadable active store (' + method + ') never authorizes a duplicate POST', async () => {
    const chrome = browser();
    chrome.backgroundFetch[method] = async () => { throw new Error('registration store offline'); };
    const seen = [];
    const { manager, info } = chrome.page({}, { fetchImpl: async (target) => { seen.push(target); return new Response(); } });
    await manager.waitForTransfer(manager.startUpload(1n, upload));
    assert.equal(info('ul').state, Failed);
    assert.match(info('ul').errorMessage, /store offline/);
    assert.deepEqual(seen, []);
    assert.equal(chrome.calls.length, 0);
  });
}

function replaceBrowserProperty(t, key, get) {
  const descriptor = Object.getOwnPropertyDescriptor(navigator, key);
  Object.defineProperty(navigator, key, { configurable: true, get });
  t.after(() => {
    if (descriptor) Object.defineProperty(navigator, key, descriptor);
    else delete navigator[key];
  });
}

test('storage blocking access to navigator.serviceWorker leaves the transfer in the page', async (t) => {
  replaceBrowserProperty(t, 'serviceWorker', () => { throw new DOMException('blocked', 'SecurityError'); });
  const { manager, info, download } = browser().page({}, {
    serviceWorker: undefined, fetchImpl: async () => new Response('ok'),
  });
  await manager.waitForTransfer(download('page'));
  assert.equal(info('page').state, Completed);
});

for (const blocked of [false, true]) {
  test((blocked ? 'blocked' : 'missing') + ' Web Locks still allow registration', async (t) => {
    replaceBrowserProperty(t, 'locks', () => {
      if (blocked) throw new DOMException('blocked', 'SecurityError');
      return undefined;
    });
    const chrome = browser();
    const { manager, download, info } = chrome.page();
    await manager.waitForTransfer(download('unlocked'));
    assert.equal(info('unlocked').state, Running);
    assert.equal(chrome.calls.length, 1);
  });
}

test('after a refusal get() confirms absence even if the ID list is still stale', async () => {
  const chrome = browser();
  const sent = [];
  chrome.backgroundFetch.fetch = async (id) => {
    chrome.backgroundFetch.getIds = async () => [id];
    throw new TypeError('no permission');
  };
  const { manager, info } = chrome.page({}, { fetchImpl: async (target) => { sent.push(target); return new Response(); } });
  await manager.waitForTransfer(manager.startUpload(1n, upload));
  assert.deepEqual(sent, [url]);
  assert.equal(info('ul').state, Completed);
});

test('two tabs starting different requests with one ID can only register the first', async (t) => {
  // Node 22 lacks Web Locks. Model their exclusive queue there, use native locks where available.
  if (!navigator.locks) {
    const tails = new Map();
    replaceBrowserProperty(t, 'locks', () => ({
      request(key, options, call) {
        const next = (tails.get(key) ?? Promise.resolve()).then(call);
        tails.set(key, next);
        return next;
      },
    }));
  }
  const chrome = browser();
  const first = chrome.page();
  const peer = chrome.page();
  const entered = Promise.withResolvers();
  const release = Promise.withResolvers();
  t.after(() => release.resolve());
  const { fetch } = chrome.backgroundFetch;
  chrome.backgroundFetch.fetch = async (...args) => {
    entered.resolve();
    await release.promise;
    return fetch(...args);
  };
  first.download('same');
  await entered.promise;
  peer.download('same', { url: url + '/different' });
  await new Promise(setImmediate);
  release.resolve();
  await Promise.all([first, peer].map(({ manager }) => manager.waitForTransfer('same')));
  assert.equal(chrome.calls.length, 1);
  assert.match(peer.states.find((s) => s.state === Failed)?.errorMessage ?? '', /already exists/);
  assert.equal(peer.info('same').url, url);
  peer.manager.cancelTransfer('same');
  assert.equal(chrome.opened[0].aborted, true);
});

const turn = () => new Promise(setImmediate);

async function restart(chrome, serviceWorker) {
  const first = chrome.page();
  await first.manager.waitForTransfer(first.manager.startUpload(1n, upload));
  chrome.closePages();
  const sent = [];
  const page = chrome.page({}, {
    ...(serviceWorker && { serviceWorker }),
    fetchImpl: async (target) => { sent.push(target); return new Response(); },
  });
  const id = page.manager.startUpload(1n, { ...upload, timeoutMs: 300 });
  return { ...page, id, sent, original: chrome.opened[0] };
}

for (const stop of ['timeout', 'timeout then close', 'close']) {
  test('a late registration after ' + stop + ' cannot resurrect the transfer', async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] });
    const chrome = browser();
    const gate = Promise.withResolvers();
    const { manager, id, states, info, sent, original } = await restart(chrome, { getRegistration: () => gate.promise });
    if (stop.startsWith('timeout')) t.mock.timers.tick(300);
    if (stop.endsWith('close')) manager.cancelSession(1n);
    const terminal = stop === 'close' ? Cancelled : Failed;
    gate.resolve({ active: {}, backgroundFetch: chrome.backgroundFetch });
    await turn();
    assert.deepEqual(states.map((s) => s.state), [Queued, terminal]);
    assert.equal(info(id).state, terminal);
    if (terminal === Failed) assert.equal(info(id).errorMessage, 'timeout');
    else assert.equal(original.aborted, true);
    assert.deepEqual(sent, []);
    assert.equal(chrome.calls.length, 1);
  });
}

for (const complete of [false, true]) {
  test('a deadline on a restored upload ' + (complete ? 'clears at completion' : 'aborts the original'), async (t) => {
    t.mock.timers.enable({ apis: ['setTimeout'] });
    const chrome = browser();
    const { manager, id, states, info, sent, original } = await restart(chrome);
    await manager.waitForTransfer(id);
    t.mock.timers.tick(299);
    assert.equal(info(id).state, Running);
    if (complete) {
      original.emit(7, 'success');
      await manager.waitForTransfer(id);
    }
    t.mock.timers.tick(1);
    await turn();
    assert.deepEqual(states.map((s) => s.state), [Queued, Running, complete ? Completed : Failed]);
    assert.equal(info(id).errorMessage, complete ? null : 'timeout');
    assert.equal(original.aborted, !complete);
    assert.equal(chrome.calls.length, 1);
    assert.deepEqual(sent, []);
  });
}

for (const action of ['cancel', 'pause', 'timeout']) {
  for (const stage of ['getRegistration', 'get']) {
    test(action + ' immediately releases a queued download stalled in ' + stage, async (t) => {
      t.mock.timers.enable({ apis: ['setTimeout'] });
      const chrome = browser();
      const gate = Promise.withResolvers();
      t.after(() => gate.resolve(undefined));
      const entered = Promise.withResolvers();
      const stall = () => { entered.resolve(); return gate.promise; };
      const serviceWorker = { getRegistration: async () => ({ active: {}, backgroundFetch: chrome.backgroundFetch }) };
      (stage === 'get' ? chrome.backgroundFetch : serviceWorker)[stage] = stall;
      const seen = [];
      const { manager, states, info, download } = chrome.page({}, {
        serviceWorker, fetchImpl: async (target) => { seen.push(target); return new Response(); },
      });
      const id = download('waiting', { timeoutMs: 300 });
      await entered.promise;
      let done = false;
      void manager.waitForTransfer(id).then(() => { done = true; });
      const pause = action === 'pause' && manager.pauseTransfer(id);
      if (action === 'cancel') manager.cancelTransfer(id);
      if (action === 'timeout') t.mock.timers.tick(300);
      await turn();
      const end = { cancel: Cancelled, pause: Paused, timeout: Failed }[action];
      assert.equal(info(id).state, end);
      assert.equal(done, true);
      if (pause) {
        const token = decodeResumeToken(await pause);
        assert.equal(token.bytesWritten, 0);
        assert.equal(token.url, url);
      }
      t.mock.timers.tick(300);
      gate.resolve(undefined);
      await turn();
      assert.deepEqual(states.map((s) => s.state), [Queued, end]);
      assert.deepEqual(seen, []);
      assert.equal(chrome.calls.length, 0);
    });
  }
}

test('cancel and pause release a wait for a busy Web Lock without registering', async (t) => {
  const requests = [];
  replaceBrowserProperty(t, 'locks', () => ({
    request(key, { signal }) {
      requests.push(signal);
      return new Promise((_, reject) => {
        signal.addEventListener('abort', () => reject(signal.reason), { once: true });
      });
    },
  }));
  const chrome = browser();
  const { manager, info, download } = chrome.page();
  download('cancel');
  download('pause');
  await turn();
  assert.equal(requests.length, 2);
  manager.cancelTransfer('cancel');
  const pause = manager.pauseTransfer('pause');
  await turn();
  assert.deepEqual([info('cancel').state, info('pause').state], [Cancelled, Paused]);
  assert.ok(requests.every((signal) => signal.aborted));
  assert.ok(await pause);
  assert.equal(chrome.calls.length, 0);
});

test('a concurrent registration appearing during the exact lookup prevents a conflicting POST', async () => {
  const chrome = browser();
  const other = { ...upload, url: url + '/elsewhere', isUpload: true, destPath: null, expectedSha256: null };
  const id = encodeFetchId('app', other);
  const original = registration(id);
  const { get } = chrome.backgroundFetch;
  chrome.backgroundFetch.get = async (key) => {
    chrome.regs.set(id, original);
    return get(key);
  };
  const { manager, info, states } = chrome.page();
  await manager.waitForTransfer(manager.startUpload(1n, upload));
  assert.equal(chrome.calls.length, 0);
  assert.match(states.find((s) => s.state === Failed)?.errorMessage ?? '', /already exists/);
  assert.equal(info('ul').url, other.url);
  manager.cancelTransfer('ul');
  assert.equal(original.aborted, true);
});

test('an exact request takes precedence when a different registration shares its caller ID', async () => {
  const chrome = browser();
  const plan = { ...upload, isUpload: true, destPath: null, expectedSha256: null };
  const exact = registration(encodeFetchId('app', plan));
  const other = registration(encodeFetchId('app', { ...plan, url: url + '/other' }));
  for (const reg of [exact, other]) chrome.regs.set(reg.id, reg);
  const { manager, info, states } = chrome.page();
  await manager.waitForTransfer(manager.startUpload(1n, upload));
  assert.equal(info('ul').url, url);
  assert.deepEqual(states.map((s) => s.state), [Queued, Running]);
  manager.cancelTransfer('ul');
  assert.equal(exact.aborted, true);
  assert.equal(other.aborted, false);
  assert.equal(chrome.calls.length, 0);
});

test('listing a session without a background ID cannot disable a concurrent delegation', async () => {
  const chrome = browser();
  const { manager, info } = chrome.page({ backgroundId: null }, { fetchImpl: async () => new Response() });
  const listing = manager.syncBackgroundTransfers(1n);
  await manager.waitForTransfer(manager.startUpload(1n, upload));
  await listing;
  assert.equal(info('ul').state, Running);
  assert.equal(chrome.calls.length, 1);
});

test('a late response cannot complete a reattached transfer after its deadline', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const held = Promise.withResolvers();
  const chrome = browser(() => ({ answer: () => held.promise }));
  const { manager, id, original, states, info } = await restart(chrome);
  await manager.waitForTransfer(id);
  original.emit(7, 'success');
  await turn();
  t.mock.timers.tick(300);
  assert.equal(info(id).errorMessage, 'timeout');
  assert.equal(original.aborted, true);
  held.resolve(new Response('late'));
  await manager.waitForTransfer(id);
  assert.deepEqual(states.map((s) => s.state), [Queued, Running, Failed]);
});

test('a same-ID owner that becomes visible during refusal confirmation prevents replay', async () => {
  const chrome = browser();
  const sent = [];
  let winner;
  chrome.backgroundFetch.fetch = async (id) => {
    winner = registration(id);
    const { get } = chrome.backgroundFetch;
    chrome.backgroundFetch.get = async (key) => {
      const result = await get(key);
      chrome.regs.set(id, winner);
      return result;
    };
    throw new TypeError('duplicate');
  };
  const { manager, info } = chrome.page({}, { fetchImpl: async (target) => { sent.push(target); return new Response(); } });
  await manager.waitForTransfer(manager.startUpload(1n, upload));
  assert.deepEqual(sent, []);
  assert.equal(info('ul').state, Running);
  manager.cancelTransfer('ul');
  assert.equal(winner.aborted, true);
});
