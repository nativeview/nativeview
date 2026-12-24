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

function createMockBgReg(id, total) {
  const listeners = [];
  return {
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
  const preExisting = createMockBgReg('bg-existing-1', 200_000);
  preExisting.downloaded = 50_000;
  regs.set('bg-existing-1', preExisting);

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
  const synced = await mgr.syncBackgroundTransfers(0n);
  assert.equal(mgr.hasBackgroundFetch(), true);
  assert.equal(synced.length, 1);
  assert.equal(synced[0].transferId, 'bg-existing-1');
  assert.equal(synced[0].bytesTransferred, 50_000n);

  // 2. Start new Background download
  const id = mgr.startDownload(0n, {
    transferId: 'bg-dl-2',
    url: 'https://example.com/archive.tar',
    destPath: '/downloads/archive.tar',
    mode: { tag: 'Background', value: { notificationTitle: 'Archive Download' } },
  });
  assert.equal(id, 'bg-dl-2');
  await mgr.waitForTransfer(id);
  assert.equal(bgFetchCalls.length, 1);
  assert.equal(bgFetchCalls[0].options.title, 'Archive Download');

  const reg = regs.get('bg-dl-2');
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

  let uploadSawFormData = false;
  const mockFetch = async (url, init) => {
    if (url.endsWith('/upload')) {
      uploadSawFormData = init.body instanceof FormData;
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
  assert.equal(uploadSawFormData, true);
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
