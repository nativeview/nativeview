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

test('openBrowserStream reads at most one chunk ahead of the credits, partial slicing, and refill', async () => {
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

  // Start with 0 credits: one chunk is read ahead and held back.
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
  assert.equal(readCalls, 1, 'one chunk ahead');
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

  // 2. A response without a body ends without any credits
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
  await empty.done;
  assert.deepEqual(events, ['head:204', 'chunk:0:true', 'closed:0']);
});

test('no-cors refuses pushed uploads before opening a stream, even on a browser that buffers them', () => {
  const request = {
    method: 'POST', url: 'https://example.com/', webOptions: { mode: 'no-cors' }, bodySource: { tag: 'Stream' },
  };
  let calls = 0;
  const fetchImpl = async () => { calls++; return new Response(); };
  for (const streamsUploads of [true, false]) {
    assert.throws(() => openBrowserStream(request, {
      onHead() {}, onChunk() {}, onClosed() {},
    }, { streamsUploads, fetchImpl }), { code: HttpStatus.InvalidArg });
  }
  assert.equal(calls, 0);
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

/** Opens a stream over `body` and collects what it reports. */
function collect(req, options) {
  const seen = { text: '', closed: null, eof: false };
  const stream = openBrowserStream(
    { method: 'GET', url: 'https://example.com/', ...req },
    {
      onHead: () => {},
      onChunk: (chunk, eof) => {
        seen.text += DEC.decode(chunk);
        seen.eof ||= eof;
      },
      onClosed: (status) => {
        seen.closed = status;
      },
    },
    options,
  );
  return { stream, seen };
}

test('a body that ends with the last credit needs no more of them', async () => {
  const { stream, seen } = collect({}, { initialReadCredits: 4, fetchImpl: async () => new Response('data') });
  await stream.done;
  assert.deepEqual(seen, { text: 'data', closed: HttpStatus.Ok, eof: true });
});

test('maxResponseBytes limits a stream', async () => {
  const fetchImpl = async () => new Response('0123456789');
  for (const [max, text, closed] of [[10, '0123456789', HttpStatus.Ok], [9, '012345678', HttpStatus.IoError]]) {
    // Credits for exactly the limit must not leave the stream waiting for more of them.
    const { stream, seen } = collect({ maxResponseBytes: max }, { initialReadCredits: max, fetchImpl });
    await stream.done;
    assert.deepEqual(seen, { text, closed, eof: closed === HttpStatus.Ok });
  }
});

test('the read timeout runs only while somebody waits for data', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const open = async (credits) => {
    let push;
    const body = new ReadableStream({ start: (ctrl) => { push = ctrl; } });
    const opened = collect({ readTimeoutMs: 100 }, { initialReadCredits: credits, fetchImpl: async () => new Response(body) });
    await new Promise(setImmediate);
    push.enqueue(ENC.encode('data'));
    await new Promise(setImmediate);
    t.mock.timers.tick(1_000);
    await new Promise(setImmediate);
    return { ...opened, push };
  };
  const waiting = await open(100);
  assert.deepEqual([waiting.seen.text, waiting.seen.closed], ['data', HttpStatus.IoError]);

  const paused = await open(4);
  assert.deepEqual([paused.seen.text, paused.seen.closed], ['data', null]);
  // Credits mean that somebody waits again.
  paused.stream.grantReadCredits(10);
  t.mock.timers.tick(1_000);
  await paused.stream.done;
  assert.equal(paused.seen.closed, HttpStatus.IoError);

  const silent = collect({ readTimeoutMs: 100 }, { fetchImpl: () => new Promise(() => {}) });
  t.mock.timers.tick(1_000);
  await silent.stream.done;
  assert.equal(silent.seen.closed, HttpStatus.IoError);
});

test('a producer waits while the network is slower', async () => {
  let reader;
  const fetchImpl = async (_url, init) => {
    reader = init.body.getReader();
    return new Promise(() => {});
  };
  const { stream } = collect({ method: 'POST', bodySource: { tag: 'Stream' } }, { fetchImpl, streamsUploads: true });
  await tick();
  let written = 0;
  const writing = (async () => {
    for (let i = 0; i < 8; i += 1) {
      await stream.writeChunk(new Uint8Array(100 * 1024), false);
      written += 1;
    }
  })();
  await tick();
  assert.equal(written, 2, 'the third part exceeds 256 KiB');
  for (let i = 0; i < 6; i += 1) await reader.read();
  await writing;
  assert.equal(written, 8);

  const stuck = stream.writeChunk(new Uint8Array(300 * 1024), false);
  stream.cancel();
  await assert.rejects(stuck, (err) => err.code === HttpStatus.Cancelled);
});

test('a browser that cannot send a stream gets the whole body', async () => {
  const bodies = [];
  const fetchImpl = async (_url, init) => {
    assert.equal(init.duplex, undefined);
    bodies.push(await new Response(init.body).text());
    return new Response('ok');
  };
  const { stream, seen } = collect({ method: 'POST', bodySource: { tag: 'Stream' } }, { fetchImpl, streamsUploads: false });
  await stream.writeChunk(ENC.encode('one '), false);
  await tick();
  assert.deepEqual(bodies, [], 'not before it is complete');
  await stream.writeChunk(ENC.encode('two'), true);
  await stream.done;
  assert.deepEqual([bodies, seen.text], [['one two'], 'ok']);
});
