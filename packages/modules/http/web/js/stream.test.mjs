import assert from 'node:assert/strict';
import { test } from 'node:test';

import { HttpStatus } from './fetch.js';
import { openBrowserStream } from './stream.js';

import { NvHttpPolicy } from './nv_http_policy.generated.js';

const ENC = new TextEncoder();
const DEC = new TextDecoder();

function tick(ms = 10) {
  return new Promise((r) => setTimeout(r, ms));
}

test('openBrowserStream enforces true zero-overread backpressure, partial slicing, and refill', async () => {
  const sourceChunks = [
    ENC.encode('0123456789'), // 10 bytes
    new Uint8Array(0),        // 0-byte chunk must be skipped without consuming credit or emitting
    ENC.encode('ABCDEF'),     // 6 bytes
  ];
  let readCalls = 0;
  let cancelled = false;

  const mockFetch = async (url) => ({
    status: 200,
    type: 'basic',
    url,
    headers: new Headers({ 'content-type': 'text/plain' }),
    body: {
      getReader() {
        let idx = 0;
        return {
          async read() {
            readCalls += 1;
            if (idx < sourceChunks.length) {
              return { done: false, value: sourceChunks[idx++] };
            }
            return { done: true, value: undefined };
          },
          async cancel() {
            cancelled = true;
          },
        };
      },
    },
  });

  let head = null;
  const received = [];
  let closedEvent = null;

  // Start with 0 credits: head arrives, reader.read() MUST NOT be called!
  const stream = openBrowserStream(
    { method: 'GET', url: 'https://example.com/stream' },
    {
      onHead: (h) => { head = h; },
      onChunk: (chunk, eof) => { received.push({ text: DEC.decode(chunk), len: chunk.byteLength, eof }); },
      onClosed: (status, metrics) => { closedEvent = { status, metrics }; },
    },
    { initialReadCredits: 0, fetchImpl: mockFetch },
  );

  await tick();
  assert.ok(head !== null);
  assert.equal(head.status, 200);
  assert.equal(readCalls, 0, 'reader.read() must NOT be called when credits == 0');
  assert.equal(received.length, 0);

  // Grant 4 credits: pulls 10-byte chunk once, delivers 4 bytes, buffers 6 bytes without calling read() again.
  stream.grantReadCredits(4);
  await tick();
  assert.equal(readCalls, 1);
  assert.deepEqual(received, [{ text: '0123', len: 4, eof: false }]);

  // Grant 4 more credits: drains from buffered pending slice with ZERO new reader.read() calls!
  stream.grantReadCredits(4);
  await tick();
  assert.equal(readCalls, 1, 'draining buffered slice must not touch reader.read()');
  assert.deepEqual(received, [
    { text: '0123', len: 4, eof: false },
    { text: '4567', len: 4, eof: false },
  ]);

  // Grant 5 credits: delivers remaining 2 bytes ("89"), skips 0-byte chunk, reads "ABCDEF" and slices 3 bytes ("ABC").
  stream.grantReadCredits(5);
  await tick();
  assert.equal(readCalls, 3);
  assert.deepEqual(received.map((r) => r.text), ['0123', '4567', '89', 'ABC']);
  assert.equal(closedEvent, null);

  // Grant 100 credits: delivers "DEF", hits EOF, emits eof=true + onClosed(Ok).
  stream.grantReadCredits(100);
  await stream.done;
  assert.equal(cancelled, false);
  assert.deepEqual(received, [
    { text: '0123', len: 4, eof: false },
    { text: '4567', len: 4, eof: false },
    { text: '89', len: 2, eof: false },
    { text: 'ABC', len: 3, eof: false },
    { text: 'DEF', len: 3, eof: false },
    { text: '', len: 0, eof: true },
  ]);
  assert.equal(closedEvent.status, HttpStatus.Ok);
  assert.equal(closedEvent.metrics.responseDecodedBytes, 16n);
});

test('openBrowserStream handles mid-stream AbortController cancellation cleanly without unhandled rejections', async () => {
  let readerCancelled = false;
  let signalAborted = false;
  let pendingReadReject = null;

  const mockFetch = async (url, init) => {
    init.signal.addEventListener('abort', () => {
      signalAborted = true;
      pendingReadReject?.(new DOMException('aborted', 'AbortError'));
    });
    let step = 0;
    return {
      status: 200,
      type: 'basic',
      url,
      headers: new Headers(),
      body: {
        getReader() {
          return {
            read() {
              step += 1;
              if (step === 1) {
                return Promise.resolve({ done: false, value: ENC.encode('first') });
              }
              return new Promise((_res, rej) => {
                pendingReadReject = rej;
              });
            },
            async cancel() {
              readerCancelled = true;
            },
          };
        },
      },
    };
  };

  let closedCount = 0;
  let closedStatus = null;
  const chunks = [];
  const stream = openBrowserStream(
    { method: 'GET', url: 'https://example.com/slow-stream' },
    {
      onHead: () => {},
      onChunk: (c) => chunks.push(DEC.decode(c)),
      onClosed: (status) => {
        closedCount += 1;
        closedStatus = status;
      },
    },
    { initialReadCredits: 64, fetchImpl: mockFetch },
  );

  await tick();
  assert.deepEqual(chunks, ['first']);
  stream.cancel();
  stream.cancel(); // duplicate cancel must be a safe no-op
  await stream.done;
  await tick();

  assert.equal(signalAborted, true);
  assert.equal(readerCancelled, true);
  assert.equal(closedCount, 1);
  assert.equal(closedStatus, HttpStatus.Cancelled);
});

test('openBrowserStream handles abrupt mid-stream reader error and bodyless 204 responses', async () => {
  // 1. Abrupt mid-stream network failure
  const failingFetch = async (url) => ({
    status: 200,
    type: 'basic',
    url,
    headers: new Headers(),
    body: {
      getReader() {
        let n = 0;
        return {
          async read() {
            n += 1;
            if (n === 1) return { done: false, value: ENC.encode('part') };
            throw new TypeError('connection reset by peer');
          },
          async cancel() {},
        };
      },
    },
  });

  let errClosed = null;
  const failing = openBrowserStream(
    { method: 'GET', url: 'https://example.com/abrupt' },
    {
      onHead: () => {},
      onChunk: () => {},
      onClosed: (status) => { errClosed = status; },
    },
    { initialReadCredits: 1024, fetchImpl: failingFetch },
  );
  await failing.done;
  assert.equal(errClosed, HttpStatus.IoError);

  // 2. Bodyless 204 waits for credit then emits EOF + Ok cleanly
  const emptyFetch = async (url) => ({
    status: 204,
    type: 'basic',
    url,
    headers: new Headers(),
    body: null,
  });
  const events = [];
  const empty = openBrowserStream(
    { method: 'GET', url: 'https://example.com/empty' },
    {
      onHead: (h) => events.push(`head:${h.status}`),
      onChunk: (c, eof) => events.push(`chunk:${c.byteLength}:${eof}`),
      onClosed: (status) => events.push(`closed:${status}`),
    },
    { initialReadCredits: 0, fetchImpl: emptyFetch },
  );
  await tick();
  assert.deepEqual(events, ['head:204']);
  empty.grantReadCredits(1);
  await empty.done;
  assert.deepEqual(events, ['head:204', 'chunk:0:true', 'closed:0']);
});

test('openBrowserStream supports re-entrant grantReadCredits inside onChunk and push upload stream', async () => {
  let receivedUpload = '';
  const echoStreamFetch = async (url, init) => {
    assert.equal(init.duplex, 'half');
    assert.ok(init.body instanceof ReadableStream);
    const reader = init.body.getReader();
    const parts = [];
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      parts.push(DEC.decode(value));
    }
    receivedUpload = parts.join('');
    return new Response(`uploaded:${receivedUpload}`, { status: 200 });
  };

  let out = '';
  let closed = null;
  const stream = openBrowserStream(
    {
      method: 'POST',
      url: 'https://example.com/upload-stream',
      bodySource: { tag: 'Stream' },
    },
    {
      onHead: () => {},
      onChunk: (c, eof) => {
        out += DEC.decode(c);
        if (!eof) stream.grantReadCredits(3);
      },
      onClosed: (st) => { closed = st; },
    },
    { initialReadCredits: 3, fetchImpl: echoStreamFetch },
  );

  await stream.writeChunk(ENC.encode('hello-'), false);
  await stream.writeChunk(ENC.encode('world'), true);
  await stream.done;

  assert.equal(receivedUpload, 'hello-world');
  assert.equal(out, 'uploaded:hello-world');
  assert.equal(closed, HttpStatus.Ok);
});

test('a stream without an explicit limit times out only while waiting for the response head', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  /** @param {AbortSignal} signal */
  const untilAborted = (signal) => new Promise((_, reject) => {
    signal.addEventListener('abort', () => reject(signal.reason), { once: true });
  });
  /** @param {{ timeoutMs?: number }} limits @param {boolean} answers */
  const open = (limits, answers) => {
    const closed = /** @type {number[]} */ ([]);
    const stream = openBrowserStream(
      { method: 'GET', url: 'https://example.com/events', ...limits },
      { onHead: () => {}, onChunk: () => {}, onClosed: (status) => closed.push(status) },
      {
        initialReadCredits: 1024,
        fetchImpl: async (url, init) => {
          if (!answers) await untilAborted(init.signal);
          return {
            status: 200,
            type: 'basic',
            url,
            headers: new Headers(),
            body: { getReader: () => ({ read: () => untilAborted(init.signal), cancel: async () => {} }) },
          };
        },
      },
    );
    return { stream, closed };
  };
  const quiet = open({}, true);
  const limited = open({ timeoutMs: 5_000 }, true);
  const silent = open({}, false);
  await new Promise((resolve) => setImmediate(resolve));

  t.mock.timers.tick(60 * 60_000);
  await Promise.all([limited.stream.done, silent.stream.done]);
  assert.deepEqual(limited.closed, [HttpStatus.IoError]);
  assert.deepEqual(silent.closed, [HttpStatus.IoError]);
  assert.deepEqual(quiet.closed, []);
  quiet.stream.cancel();
  await quiet.stream.done;
  assert.deepEqual(quiet.closed, [HttpStatus.Cancelled]);
});

test('a pushed body is not timed, and a limit no timer can express does not fire at once', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const closed = [];
  const open = (extra) => openBrowserStream(
    { method: 'POST', url: 'https://example.com/up', ...extra },
    { onHead: () => {}, onChunk: () => {}, onClosed: (status) => closed.push(status) },
    {
      fetchImpl: (url, init) => new Promise((_, reject) => {
        init.signal.addEventListener('abort', () => reject(init.signal.reason), { once: true });
      }),
    },
  );
  const pushed = open({ bodySource: { tag: 'Stream' } });
  const huge = open({ timeoutMs: 2 ** 32 - 1 });
  t.mock.timers.tick(10 * NvHttpPolicy.defaultTimeoutMs);
  assert.deepEqual(closed, []);

  await pushed.writeChunk(ENC.encode('end'), true);
  t.mock.timers.tick(NvHttpPolicy.defaultTimeoutMs);
  await pushed.done;
  assert.deepEqual(closed, [HttpStatus.IoError]);
  huge.cancel();
  await huge.done;
});
