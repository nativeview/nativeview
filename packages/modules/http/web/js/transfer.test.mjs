import assert from 'node:assert/strict';
import { test } from 'node:test';

import { HttpStatus } from './fetch.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import {
  BrowserTransferManager,
  TransferStateCode,
  decodeResumeToken,
  parseContentRange,
} from './transfer.js';

const ENC = new TextEncoder();
const DEC = new TextDecoder();

function createMockBgReg(id, total, answer = () => new Response('content')) {
  const listeners = [];
  return {
    matchAll: async () => [{ responseReady: Promise.resolve(answer()) }],
    id,
    downloaded: 0,
    downloadTotal: total,
    result: '',
    failureReason: '',
    aborted: false,
    addEventListener(type, fn) {
      if (type === 'progress') listeners.push(fn);
    },
    emitProgress(downloaded, result = '', failureReason = '') {
      this.downloaded = downloaded;
      this.result = result;
      this.failureReason = failureReason;
      for (const fn of listeners) fn();
    },
    async abort() {
      this.aborted = true;
      this.result = 'failure';
      this.failureReason = 'aborted';
      return true;
    },
  };
}

test('BrowserTransferManager delegates Background mode to Service Worker Background Fetch with throttled progress and getIds re-attachment', async () => {
  const regs = new Map();
  const fetchId = (id, session = 'app') => `${session}\u001f${id}`;
  const preExisting = createMockBgReg('bg-existing-1', 200_000);
  preExisting.downloaded = 50_000;
  regs.set(fetchId('bg-existing-1'), preExisting);
  regs.set(fetchId('foreign', 'other'), createMockBgReg('foreign', 1));

  const bgFetchCalls = [];
  const mockSw = {
    async getRegistration() {
      return {
        backgroundFetch: {
          async fetch(id, requests, options) {
            bgFetchCalls.push({ id, requests, options });
            const reg = createMockBgReg(id, 300_000);
            regs.set(id, reg);
            return reg;
          },
          async get(id) {
            return regs.get(id);
          },
          async getIds() {
            return Array.from(regs.keys());
          },
        },
      };
    },
  };

  let clockMs = 1_000;
  const progressEvents = [];
  const stateEvents = [];
  const mgr = new BrowserTransferManager({
    serviceWorker: mockSw,
    nowFn: () => clockMs,
    onProgress: (p) => progressEvents.push(p),
    onState: (s) => stateEvents.push(s),
  });

  // 1. Re-attach active registration via getIds()
  mgr.openSession(1n, { omitCredentials: false, backgroundId: 'app' });
  const synced = await mgr.syncBackgroundTransfers(1n);
  assert.equal(mgr.hasBackgroundFetch(), true);
  assert.equal(synced.length, 1);
  assert.equal(synced[0].transferId, 'bg-existing-1');
  assert.equal(synced[0].bytesTransferred, 50_000n);

  // 2. Start new Background download
  const id = mgr.startDownload(1n, {
    transferId: 'bg-dl-2',
    url: 'https://example.com/archive.tar',
    destPath: '/downloads/archive.tar',
    mode: { tag: 'Background', value: { notificationTitle: 'Archive Download' } },
  });
  assert.equal(id, 'bg-dl-2');
  await mgr.waitForTransfer(id);
  assert.equal(bgFetchCalls.length, 1);
  assert.equal(bgFetchCalls[0].options.title, 'Archive Download');
  assert.equal(bgFetchCalls[0].requests[0].redirect, 'error');

  const reg = regs.get(fetchId('bg-dl-2'));
  // First progress fires immediately
  reg.emitProgress(1_000);
  assert.equal(progressEvents.length, 1);
  // Tiny delta within PROGRESS_MIN_INTERVAL_MS MUST be throttled
  clockMs += 10;
  reg.emitProgress(2_000);
  assert.equal(progressEvents.length, 1, 'small delta within interval must be throttled');
  // Delta >= PROGRESS_MIN_BYTES_DELTA fires immediately even within interval
  clockMs += 10;
  reg.emitProgress(2_000 + NvHttpPolicy.progressMinBytesDelta);
  assert.equal(progressEvents.length, 2);
  // Interval >= PROGRESS_MIN_INTERVAL_MS fires even for small delta
  clockMs += NvHttpPolicy.progressMinIntervalMs;
  reg.emitProgress(2_000 + NvHttpPolicy.progressMinBytesDelta + 100);
  assert.equal(progressEvents.length, 3);
  // Completion forces final progress + Completed state
  reg.emitProgress(300_000, 'success');
  assert.equal(progressEvents.length, 4);
  assert.equal(progressEvents[3].bytesTransferred, 300_000n);
  await mgr.waitForTransfer(id);
  assert.equal(DEC.decode(mgr.getDownloadedBytes(id)), 'content', 'the page gets what the browser fetched');
  await assert.rejects(mgr.pauseTransfer('bg-existing-1'), (err) => err.code === HttpStatus.Unsupported);
  assert.ok(stateEvents.some((e) => e.transferId === 'bg-dl-2' && e.state === TransferStateCode.Completed));

  // 3. Cancel active re-attached Background Fetch calls bgReg.abort()
  mgr.cancelTransfer('bg-existing-1');
  assert.equal(preExisting.aborted, true);
  assert.ok(stateEvents.some((e) => e.transferId === 'bg-existing-1' && e.state === TransferStateCode.Cancelled));
});

test('BrowserTransferManager falls back to foreground resumable Range + If-Range pause/resume (206 append and 200 restart)', async () => {
  const fullPayload = ENC.encode('AAAABBBBCCCCDDDD'); // 16 bytes
  let etag = '"v1"';
  const seenRequests = [];

  let releaseSecondChunk;
  const secondChunkGate = new Promise((r) => { releaseSecondChunk = r; });

  const mockFetch = async (url, init) => {
    const range = init.headers.get('range');
    const ifRange = init.headers.get('if-range');
    seenRequests.push({ url, range, ifRange });

    if (range) {
      const m = /^bytes=(\d+)-$/.exec(range);
      const start = Number(m[1]);
      if (ifRange && ifRange !== etag) {
        // Validator changed -> 200 full restart with updated content!
        const updated = ENC.encode('NEW-CONTENT-V2!!');
        return new Response(updated, {
          status: 200,
          headers: { etag, 'content-length': String(updated.byteLength) },
        });
      }
      const tail = fullPayload.subarray(start);
      return new Response(tail, {
        status: 206,
        headers: {
          etag,
          'content-range': `bytes ${start}-${fullPayload.byteLength - 1}/${fullPayload.byteLength}`,
          'content-length': String(tail.byteLength),
        },
      });
    }

    // Initial request streams 8 bytes then waits on gate so test can pause mid-flight.
    let step = 0;
    return {
      status: 200,
      url,
      headers: new Headers({ etag, 'content-length': String(fullPayload.byteLength) }),
      body: {
        getReader() {
          return {
            async read() {
              step += 1;
              if (step === 1) return { done: false, value: fullPayload.subarray(0, 8) };
              await secondChunkGate;
              if (init.signal?.aborted) throw new DOMException('aborted', 'AbortError');
              if (step === 2) return { done: false, value: fullPayload.subarray(8) };
              return { done: true, value: undefined };
            },
            async cancel() {},
          };
        },
      },
    };
  };

  // Service Worker returns undefined registration -> must NOT hang on ready, falls back immediately!
  const noSw = {
    async getRegistration() { return undefined; },
    ready: new Promise(() => {}), // deliberately never resolves!
  };

  const states = [];
  const mgr = new BrowserTransferManager({
    fetchImpl: mockFetch,
    serviceWorker: noSw,
    onState: (e) => states.push(e),
  });

  // Request Background mode; falls back cleanly to foreground streaming.
  const dl1 = mgr.startDownload(0n, {
    url: 'https://example.com/file.bin',
    destPath: '/tmp/file.bin',
    mode: { tag: 'Background', value: { notificationTitle: 'Fallback test' } },
  });

  // Wait until first 8 bytes arrive
  for (let i = 0; i < 30; i += 1) {
    if (mgr.listTransfers(0n)[0]?.bytesTransferred === 8n) break;
    await new Promise((r) => setTimeout(r, 5));
  }
  assert.equal(mgr.listTransfers(0n)[0].bytesTransferred, 8n);

  // Pause mid-download and collect resume token
  const pausePromise = mgr.pauseTransfer(dl1);
  releaseSecondChunk();
  const token = await pausePromise;
  assert.ok(token instanceof Uint8Array);
  const decoded = decodeResumeToken(token);
  assert.equal(decoded.bytesWritten, 8);
  assert.equal(decoded.etag, '"v1"');

  // 1. Resume with matching ETag -> 206 Partial Content + SHA-256 verification!
  const expectedSha = new Uint8Array(await crypto.subtle.digest('SHA-256', fullPayload));
  const dl2 = mgr.resumeTransfer(0n, {
    resumeToken: token,
    expectedSha256: expectedSha,
  });
  await mgr.waitForTransfer(dl2);
  assert.equal(seenRequests[1].range, 'bytes=8-');
  assert.equal(seenRequests[1].ifRange, '"v1"');
  assert.equal(DEC.decode(mgr.getDownloadedBytes(dl2)), 'AAAABBBBCCCCDDDD');
  assert.ok(states.some((e) => e.transferId === dl2 && e.state === TransferStateCode.Completed && e.statusCode === 206));

  // 2. Resume with mismatched ETag -> server sends 200 OK -> discards partial and downloads new content!
  etag = '"v2"';
  mgr.partials.set(decoded.partialKey, { chunks: [fullPayload.subarray(0, 8)], bytesWritten: 8 });
  const dl3 = mgr.resumeTransfer(0n, { resumeToken: token });
  await mgr.waitForTransfer(dl3);
  assert.equal(DEC.decode(mgr.getDownloadedBytes(dl3)), 'NEW-CONTENT-V2!!');
  assert.ok(states.some((e) => e.transferId === dl3 && e.state === TransferStateCode.Completed && e.statusCode === 200));

  // 3. Corrupted resume token throws HttpStatus.Codec
  assert.throws(
    () => mgr.resumeTransfer(0n, { resumeToken: ENC.encode('not-json') }),
    (err) => err.code === HttpStatus.Codec,
  );
});

test('BrowserTransferManager verifies SHA-256 mismatch failure, Content-Range parser, and multipart uploads', async () => {
  assert.deepEqual(parseContentRange('bytes 10-19/100'), { start: 10, end: 19, total: 100 });
  assert.deepEqual(parseContentRange('bytes 0-5/*'), { start: 0, end: 5, total: null });
  assert.equal(parseContentRange('invalid'), null);

  let uploadSawMultipart = false;
  const mockFetch = async (url, init) => {
    if (url.endsWith('/upload')) {
      uploadSawMultipart = init.body instanceof Blob && init.headers.get('content-type').startsWith('multipart/form-data');
      return new Response('ok', { status: 201 });
    }
    return new Response(ENC.encode('actual-data'), { status: 200 });
  };

  const states = [];
  const mgr = new BrowserTransferManager({
    fetchImpl: mockFetch,
    serviceWorker: null,
    onState: (e) => states.push(e),
  });

  // SHA-256 mismatch must fail cleanly
  const badSha = new Uint8Array(32).fill(0xab);
  const badDl = mgr.startDownload(0n, {
    url: 'https://example.com/bad-hash',
    destPath: '/tmp/bad.bin',
    expectedSha256: badSha,
  });
  await mgr.waitForTransfer(badDl);
  const failedState = states.find((s) => s.transferId === badDl && s.state === TransferStateCode.Failed);
  assert.ok(failedState);
  assert.match(failedState.errorMessage, /SHA-256/);

  // Multipart foreground upload
  const ul = mgr.startUpload(0n, {
    url: 'https://example.com/upload',
    method: 'POST',
    body: {
      tag: 'Multipart',
      boundary: null,
      parts: [{ name: 'file', filename: 'a.txt', contentType: 'text/plain', source: { tag: 'Bytes', value: ENC.encode('hi') } }],
    },
  });
  await mgr.waitForTransfer(ul);
  assert.equal(uploadSawMultipart, true);
  assert.ok(states.some((s) => s.transferId === ul && s.state === TransferStateCode.Completed && s.statusCode === 201));
});

test('a foreground download fails once the server stops sending, however long it ran before', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  /** @type {(value: { done: boolean, value?: Uint8Array }) => void} */
  let deliver = () => {};
  const states = [];
  const manager = new BrowserTransferManager({
    fetchImpl: async (url, init) => ({
      status: 200,
      url,
      headers: new Headers(),
      body: {
        getReader: () => ({
          read: () => new Promise((resolve, reject) => {
            deliver = resolve;
            init.signal.addEventListener('abort', () => reject(init.signal.reason), { once: true });
          }),
          cancel: async () => {},
        }),
      },
    }),
    onState: (event) => states.push(event.state),
  });
  manager.startDownload(0n, { transferId: 'stalled', url: 'https://example.com/big', destPath: 'big.bin' });
  await settle();
  for (let i = 0; i < 5; i += 1) {
    t.mock.timers.tick(NvHttpPolicy.transferIdleTimeoutMs - 1);
    deliver({ done: false, value: ENC.encode('x') });
    await settle();
  }
  assert.ok(!states.includes(TransferStateCode.Failed));
  t.mock.timers.tick(NvHttpPolicy.transferIdleTimeoutMs);
  await settle();
  assert.equal(states.at(-1), TransferStateCode.Failed);
});

test('a range response that stops short or starts elsewhere never completes a download', async () => {
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  for (const contentRange of ['bytes 4-5/12', 'bytes 6-11/12', null]) {
    let calls = 0;
    let pull = () => {};
    const states = [];
    const manager = new BrowserTransferManager({
      fetchImpl: async (url) => {
        calls += 1;
        const first = calls === 1;
        const headers = new Headers(first ? { etag: '"v1"' } : {});
        if (!first && contentRange) headers.set('content-range', contentRange);
        let sent = false;
        return {
          status: first ? 200 : 206,
          url,
          headers,
          body: {
            getReader: () => ({
              read: async () => {
                if (!sent) {
                  sent = true;
                  return { done: false, value: ENC.encode(first ? 'abcd' : 'ef') };
                }
                if (first) await new Promise((resolve) => { pull = () => resolve(undefined); });
                return { done: true };
              },
              cancel: async () => pull(),
            }),
            cancel: async () => {},
          },
        };
      },
      onState: (event) => states.push(event.state),
    });
    manager.startDownload(0n, { transferId: 'part', url: 'https://example.com/f', destPath: 'f' });
    await settle();
    const pausing = manager.pauseTransfer('part');
    pull();
    const token = await pausing;
    assert.ok(token);
    states.length = 0;
    manager.resumeTransfer(0n, { transferId: 'part', resumeToken: token });
    for (let i = 0; i < 10; i += 1) await settle();
    assert.equal(states.at(-1), TransferStateCode.Failed, String(contentRange));
  }
});

test('background fetches are checked like other downloads and forgotten when acknowledged', async () => {
  const regs = new Map();
  const answers = { ok: () => new Response('content'), missing: () => new Response('no', { status: 404 }) };
  const backgroundFetch = {
    async fetch(id) {
      const name = id.split('\u001f')[1];
      const reg = createMockBgReg(id, 7, name === 'missing' ? answers.missing : answers.ok);
      regs.set(name, reg);
      return reg;
    },
    get: async (id) => regs.get(id.split('\u001f')[1]),
    getIds: async () => [...regs.values()].map((r) => r.id),
  };
  const serviceWorker = { getRegistration: async () => ({ backgroundFetch }) };
  const mgr = new BrowserTransferManager({ serviceWorker });
  mgr.openSession(1n, { omitCredentials: false, backgroundId: 'app' });
  assert.throws(
    () => mgr.openSession(2n, { omitCredentials: false, backgroundId: 'app' }),
    (err) => err.code === HttpStatus.InvalidArg,
  );
  const start = async (transferId, expectedSha256 = null) => {
    mgr.startDownload(1n, { transferId, url: 'https://a.test/', destPath: 'f', expectedSha256, mode: { tag: 'Background', value: {} } });
    await mgr.waitForTransfer(transferId);
    regs.get(transferId).emitProgress(7, 'success');
    await mgr.waitForTransfer(transferId);
    return mgr.listTransfers(1n).find((t) => t.transferId === transferId);
  };
  assert.equal((await start('good')).state, TransferStateCode.Completed);
  assert.equal((await start('changed', new Uint8Array(32))).state, TransferStateCode.Failed);
  const missing = await start('missing');
  assert.deepEqual([missing.state, missing.statusCode], [TransferStateCode.Failed, 404]);

  // The next page finds what has ended in the meantime.
  const next = new BrowserTransferManager({ serviceWorker });
  next.openSession(5n, { omitCredentials: false, backgroundId: 'app' });
  await next.syncBackgroundTransfers(5n);
  await next.waitForTransfer('good');
  assert.equal(DEC.decode(next.getDownloadedBytes('good')), 'content');

  mgr.ackBackgroundSession('app');
  assert.deepEqual(mgr.listTransfers(1n), []);
  assert.throws(() => mgr.ackBackgroundSession('unknown'), (err) => err.code === HttpStatus.NotFound);
});

/** Downloads 4 of 8 bytes and pauses. */
async function pausedAt4(headers, seen = []) {
  const fetchImpl = async (url, init) => {
    seen.push(init.headers.get('range'));
    if (init.headers.get('range')) {
      return new Response('5678', { status: 206, headers: { ...headers(true), 'content-range': 'bytes 4-7/8' } });
    }
    let sent = false;
    const body = new ReadableStream({
      pull(ctrl) {
        if (!sent) ctrl.enqueue(ENC.encode('1234'));
        sent = true;
        if (seen.length > 1) { ctrl.enqueue(ENC.encode('5678')); ctrl.close(); }
        else return new Promise((_, reject) => init.signal.addEventListener('abort', () => reject(new Error('aborted'))));
      },
    });
    return new Response(body, { headers: headers(false) });
  };
  const mgr = new BrowserTransferManager({ fetchImpl, serviceWorker: null });
  const id = mgr.startDownload(0n, { transferId: 'd', url: 'https://a.test/', destPath: 'f' });
  while (mgr.listTransfers(0n)[0].bytesTransferred < 4n) await new Promise((r) => setTimeout(r, 1));
  return { mgr, id, seen, fetchImpl, token: await mgr.pauseTransfer(id) };
}

test('a download continues only when the server can prove that the file is the same', async () => {
  const cases = [
    [() => ({ etag: '"1"' }), 'bytes=4-'],
    [() => ({ 'last-modified': 'Wed, 21 Oct 2015 07:28:00 GMT' }), 'bytes=4-'],
    [() => ({ etag: 'W/"1"' }), null],
    [() => ({}), null],
  ];
  for (const [headers, range] of cases) {
    const { mgr, id, seen, token } = await pausedAt4(headers);
    mgr.resumeTransfer(0n, { transferId: id, resumeToken: token });
    await mgr.waitForTransfer(id);
    assert.equal(seen[1], range);
    assert.equal(DEC.decode(mgr.getDownloadedBytes(id)), '12345678');
  }
  const { mgr, id, token } = await pausedAt4((isRange) => ({ etag: isRange ? '"2"' : '"1"' }));
  mgr.resumeTransfer(0n, { transferId: id, resumeToken: token });
  await mgr.waitForTransfer(id);
  assert.equal(mgr.listTransfers(0n)[0].state, TransferStateCode.Failed);
  assert.equal(mgr.getDownloadedBytes(id), null);
});

test('a download resumed after a reload starts again instead of missing its beginning', async () => {
  const { token, seen, fetchImpl } = await pausedAt4(() => ({ etag: '"1"' }));
  const reloaded = new BrowserTransferManager({ fetchImpl, serviceWorker: null });
  const id = reloaded.resumeTransfer(0n, { resumeToken: token });
  await reloaded.waitForTransfer(id);
  assert.equal(seen[1], null);
  assert.equal(DEC.decode(reloaded.getDownloadedBytes(id)), '12345678');
});

test('transfer IDs are unique, uploads cannot be paused, and sessions can be anonymous', async () => {
  const inits = [];
  const fetchImpl = async (_url, init) => {
    inits.push(init);
    return new Promise((_, reject) => init.signal.addEventListener('abort', () => reject(new Error('aborted'))));
  };
  const mgr = new BrowserTransferManager({ fetchImpl, serviceWorker: null });
  mgr.openSession(3n, { omitCredentials: true, backgroundId: null });
  const download = { transferId: 'same', url: 'https://a.test/', destPath: 'f' };
  mgr.startDownload(3n, download);
  assert.throws(() => mgr.startDownload(3n, download), (err) => err.code === HttpStatus.InvalidArg);
  const upload = mgr.startUpload(3n, { url: 'https://a.test/', body: { tag: 'Bytes', value: ENC.encode('x') } });
  await assert.rejects(mgr.pauseTransfer(upload), (err) => err.code === HttpStatus.Unsupported);
  assert.deepEqual(inits.map((i) => [i.credentials, i.redirect]), [['omit', 'manual'], ['omit', 'manual']]);
  mgr.cancelAll();
});

test('background fetch settlement enforces captured policy, canonical URL matching, opaque rejection, and pre-buffer cancel', async () => {
  const mockResp = (overrides = {}) => {
    let bodyCancelled = 0;
    let buffered = 0;
    return {
      ok: true,
      status: 200,
      type: 'basic',
      redirected: false,
      url: 'https://a.test/file',
      body: { cancel: async () => { bodyCancelled += 1; } },
      arrayBuffer: async () => { buffered += 1; return ENC.encode('ok').buffer; },
      get bodyCancelled() { return bodyCancelled; },
      get buffered() { return buffered; },
      ...overrides,
    };
  };
  const makeReg = (id, record, result = 'success') => {
    const reg = createMockBgReg(id, 2);
    reg.result = result;
    reg.matchAll = async () => [record];
    return reg;
  };

  // 1. Re-attached transfers: mismatch via record.request.url, insecure/unverified empty response.url, canonical match, opaque
  const mismatchResp = mockResp({ url: 'https://evil.test/file' });
  const opaqueResp = mockResp({ type: 'opaque', url: '' });
  const canonResp = mockResp({ url: 'https://A.TEST:443/file' });
  const regs = new Map([
    ['app\u001fmismatch', makeReg('app\u001fmismatch', { request: { url: 'https://a.test/file' }, responseReady: Promise.resolve(mismatchResp) })],
    ['app\u001finsecure-empty', makeReg('app\u001finsecure-empty', { request: { url: 'http://a.test/file' }, responseReady: Promise.resolve(new Response('x')) })],
    ['app\u001funverified-empty', makeReg('app\u001funverified-empty', { responseReady: Promise.resolve(new Response('x')) })],
    ['app\u001fcanonical', makeReg('app\u001fcanonical', { request: { url: 'https://a.test/file' }, responseReady: Promise.resolve(canonResp) })],
    ['app\u001fopaque', makeReg('app\u001fopaque', { request: { url: 'https://a.test/file' }, responseReady: Promise.resolve(opaqueResp) })],
  ]);
  const sw = {
    getRegistration: async () => ({
      backgroundFetch: {
        fetch: async () => { throw new Error('unused'); },
        get: async (id) => regs.get(id),
        getIds: async () => [...regs.keys()],
      },
    }),
  };
  const mgr = new BrowserTransferManager({ serviceWorker: sw });
  mgr.openSession(1n, { omitCredentials: false, backgroundId: 'app', schemePolicy: 'HttpsOnly' });
  await mgr.syncBackgroundTransfers(1n);
  for (const id of ['mismatch', 'insecure-empty', 'unverified-empty', 'canonical', 'opaque']) {
    await mgr.waitForTransfer(id);
  }
  const byId = new Map(mgr.listTransfers(1n).map((t) => [t.transferId, t]));
  assert.equal(byId.get('mismatch').state, TransferStateCode.Failed);
  assert.equal(byId.get('mismatch').url, 'https://a.test/file');
  assert.equal(mismatchResp.bodyCancelled, 1);
  assert.equal(mismatchResp.buffered, 0);
  assert.equal(byId.get('insecure-empty').state, TransferStateCode.Failed);
  assert.equal(byId.get('unverified-empty').state, TransferStateCode.Failed);
  assert.equal(byId.get('canonical').state, TransferStateCode.Completed);
  assert.equal(byId.get('canonical').url, 'https://a.test/file');
  assert.equal(DEC.decode(mgr.getDownloadedBytes('canonical')), 'ok');
  assert.equal(byId.get('opaque').state, TransferStateCode.Failed);
  assert.equal(opaqueResp.bodyCancelled, 1);
  assert.equal(opaqueResp.buffered, 0);

  // 2. Captured schemePolicy survives session removal, and post-cancel skips response.arrayBuffer()
  const pendingResp = Promise.withResolvers();
  const cancelReg = makeReg('s2\u001fcancelled', { request: { url: 'https://a.test/big' }, responseReady: pendingResp.promise }, '');
  const detachedResp = mockResp({ url: 'http://a.test/downgrade' });
  const detachedReg = makeReg('s2\u001fdetached', { request: { url: 'https://a.test/ok' }, responseReady: Promise.resolve(detachedResp) }, '');
  const regs2 = new Map([['s2\u001fcancelled', cancelReg], ['s2\u001fdetached', detachedReg]]);
  const mgr2 = new BrowserTransferManager({
    serviceWorker: {
      getRegistration: async () => ({
        backgroundFetch: {
          fetch: async () => { throw new Error('unused'); },
          get: async (id) => regs2.get(id),
          getIds: async () => [...regs2.keys()],
        },
      }),
    },
  });
  mgr2.openSession(2n, { omitCredentials: false, backgroundId: 's2', schemePolicy: 'HttpsOnly' });
  await mgr2.syncBackgroundTransfers(2n);

  // Start settling, then cancel before responseReady resolves -> body cancelled, arrayBuffer never called.
  cancelReg.emitProgress(2, 'success');
  mgr2.cancelTransfer('cancelled');
  const lateResp = mockResp({ url: 'https://a.test/big' });
  pendingResp.resolve(lateResp);
  await mgr2.waitForTransfer('cancelled');
  assert.equal(lateResp.bodyCancelled, 1);
  assert.equal(lateResp.buffered, 0);

  // Remove session before settle runs -> captured HttpsOnly still rejects http:// response.
  mgr2.sessions.delete(2n);
  detachedReg.emitProgress(2, 'success');
  await mgr2.waitForTransfer('detached');
  assert.equal(mgr2.transfers.get('detached').info.state, TransferStateCode.Failed);
  assert.equal(detachedResp.bodyCancelled, 1);
  assert.equal(detachedResp.buffered, 0);
});
