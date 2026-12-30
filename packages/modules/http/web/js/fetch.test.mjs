import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  HttpStatus,
  buildMultipartBody,
  buildRequestInit,
  resolveRequestBounds,
  sendBrowserHttp,
  validateBrowserUrl,
} from './fetch.js';
import { HttpProtocolCode } from './metrics.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';

test('validateBrowserUrl enforces scheme, length, userinfo, and control chars', () => {
  assert.equal(validateBrowserUrl('https://example.com/a?b=1'), 'https://example.com/a?b=1');
  assert.throws(
    () => validateBrowserUrl('file:///etc/passwd'),
    (err) => err.code === HttpStatus.PermissionDenied,
  );
  assert.throws(
    () => validateBrowserUrl('javascript:alert(1)'),
    (err) => err.code === HttpStatus.PermissionDenied,
  );
  assert.throws(
    () => validateBrowserUrl('https://user:pass@example.com/'),
    (err) => err.code === HttpStatus.InvalidArg,
  );
  const tooLong = `https://example.com/${'a'.repeat(NvHttpPolicy.maxUrlBytes + 16)}`;
  assert.throws(
    () => validateBrowserUrl(tooLong),
    (err) => err.code === HttpStatus.InvalidArg,
  );
});

test('resolveRequestBounds clamps to single-sourced NvHttpPolicy ceilings and supports redirectPolicyOverride', () => {
  const def = resolveRequestBounds({ method: 'GET', url: 'https://example.com/' });
  assert.equal(def.timeoutMs, NvHttpPolicy.defaultTimeoutMs);
  assert.equal(def.maxResponseBytes, NvHttpPolicy.maxResponseBytes);
  assert.equal(def.maxRedirects, NvHttpPolicy.maxRedirects);

  const clamped = resolveRequestBounds({
    method: 'POST',
    url: 'https://example.com/',
    timeoutMs: 3_000,
    maxResponseBytes: NvHttpPolicy.maxResponseBytes * 10,
    followRedirects: false,
  });
  assert.equal(clamped.timeoutMs, 3_000);
  assert.equal(clamped.maxResponseBytes, NvHttpPolicy.maxResponseBytes);
  assert.equal(clamped.maxRedirects, 0);

  const manualOverride = resolveRequestBounds({
    method: 'GET',
    url: 'https://example.com/',
    followRedirects: true,
    redirectPolicyOverride: { tag: 'Manual' },
  });
  assert.equal(manualOverride.maxRedirects, 0);

  const followOverride = resolveRequestBounds({
    method: 'GET',
    url: 'https://example.com/',
    followRedirects: false,
    redirectPolicyOverride: { tag: 'Follow', maxHops: 99 },
  });
  assert.equal(followOverride.maxRedirects, 99);
  // Only an own limit has to be counted; the default leaves redirects to the browser.
  const own = resolveRequestBounds({ redirectPolicyOverride: { tag: 'Follow', maxHops: NvHttpPolicy.maxRedirects } });
  assert.deepEqual([def.countsHops, followOverride.countsHops, own.countsHops], [false, true, true]);
});

test('no-cors accepts safelisted request headers and MIME parameters up to the combined byte limit', () => {
  const request = { url: 'https://example.com/', method: 'POST', webOptions: { mode: 1 } };
  for (const type of ['TEXT/PLAIN ; charset=UTF-8', 'multipart/form-data; boundary=example', 'application/x-www-form-urlencoded']) {
    const headers = [
      { name: 'AcCePt', value: 'a'.repeat(125) }, { name: 'Accept', value: 'b' },
      { name: 'Accept-Language', value: 'de-DE, en;q=0.8, *;q=0.2' },
      { name: 'Content-Language', value: 'de' }, { name: 'Content-Type', value: type },
    ];
    const { init } = buildRequestInit({ ...request, headers });
    assert.equal(init.headers.get('accept').length, 128);
    assert.equal(init.headers.get('content-type'), type);
  }
});

test('no-cors trims spaces around the media type inferred from a Blob', () => {
  const request = { url: 'https://example.com/', method: 'POST', webOptions: { mode: 'no-cors' } };
  for (const type of [' text/plain', '   TEXT/PLAIN; charset=UTF-8   ', ' application/x-www-form-urlencoded ']) {
    const body = new Blob(['content'], { type });
    assert.equal(buildRequestInit({ ...request, body }).init.body, body);
  }
  for (const type of [' application/json ', ' text/plain+json ', ' text/plain; charset="utf-8" ']) {
    const body = new Blob(['{}'], { type });
    assert.throws(() => buildRequestInit({ ...request, body }), { code: HttpStatus.InvalidArg });
  }
});

test('no-cors refuses headers Fetch would silently drop', () => {
  const request = { url: 'https://example.com/', method: 'POST', webOptions: { mode: 'no-cors' } };
  for (const [name, value] of [
    ['Authorization', 'Bearer x'], ['X-Api-Key', 'private'], ['Cookie', 'a=1'], ['Range', 'bytes=0-1'],
    ['Accept', 'x'.repeat(129)], ['Accept', 'a:b'], ['Accept', 'a\x7fb'], ['Accept', 'x@y'],
    ['Accept-Language', 'en_US'], ['Content-Language', 'en\tGB'], ['Content-Language', 'é'],
    ['Content-Type', 'application/json'], ['Content-Type', 'text/plain+json'],
    ['Content-Type', 'text/plain, application/json'], ['Content-Type', 'text/plain;charset="utf-8"'],
    ['Content-Type', 'text/plain;boundary=foo(bar)'], ['Content-Type', 'text/plain\u00a0'],
  ]) {
    const headers = [{ name, value }];
    assert.throws(() => buildRequestInit({ ...request, headers }), { code: HttpStatus.InvalidArg }, name + ' ' + value);
    assert.doesNotThrow(() => buildRequestInit({ ...request, headers, webOptions: { mode: 'cors' } }));
  }
  const combined = [{ name: 'Accept', value: 'a'.repeat(126) }, { name: 'accept', value: 'b' }];
  assert.throws(() => buildRequestInit({ ...request, headers: combined }), { code: HttpStatus.InvalidArg });
  const headers = [{ name: 'Content-Type', value: 'application/json' }];
  for (const body of [{ body: new FormData() }, { bodySource: { tag: 'Multipart', parts: [] } }]) {
    assert.throws(() => buildRequestInit({ ...request, headers, ...body }), { code: HttpStatus.InvalidArg });
  }
  for (const extra of [
    { cachePolicyOverride: 3 },
    { body: new Blob(['{}'], { type: 'application/json' }) },
    { bodySource: { tag: 'Multipart', boundary: 'unsafe@boundary', parts: [] } },
  ]) assert.throws(() => buildRequestInit({ ...request, ...extra }), { code: HttpStatus.InvalidArg });
});

test('buildRequestInit maps every WebFetchOptions enum variant, cache modes, and custom methods', () => {
  const cases = [
    { credentials: 0, expectedCred: 'same-origin', mode: 0, expectedMode: 'cors', priority: 0, expectedPrio: 'auto', cache: 0, expectedCache: 'default' },
    { credentials: 1, expectedCred: 'include', mode: 1, expectedMode: 'no-cors', priority: 1, expectedPrio: 'high', cache: 1, expectedCache: 'reload' },
    { credentials: 2, expectedCred: 'omit', mode: 2, expectedMode: 'same-origin', priority: 2, expectedPrio: 'low', cache: 2, expectedCache: 'force-cache' },
    { credentials: 'omit', expectedCred: 'omit', mode: 'cors', expectedMode: 'same-origin', priority: 'low', expectedPrio: 'low', cache: 3, expectedCache: 'only-if-cached' },
    { credentials: 'include', expectedCred: 'include', mode: 'same-origin', expectedMode: 'same-origin', priority: 'high', expectedPrio: 'high', cache: 4, expectedCache: 'no-store' },
  ];

  for (const tc of cases) {
    const built = buildRequestInit({
      method: 'GET',
      url: 'https://example.com/opts',
      cachePolicyOverride: tc.cache,
      webOptions: {
        credentials: tc.credentials,
        mode: tc.mode,
        referrerPolicy: 'strict-origin-when-cross-origin',
        integrity: 'sha384-abc123',
        priority: tc.priority,
        keepalive: true,
      },
    });
    assert.equal(built.init.credentials, tc.expectedCred);
    assert.equal(built.init.mode, tc.expectedMode);
    assert.equal(built.init.cache, tc.expectedCache);
    assert.equal(built.init.referrerPolicy, 'strict-origin-when-cross-origin');
    assert.equal(built.init.integrity, 'sha384-abc123');
    assert.equal(built.init.priority, tc.expectedPrio);
    assert.equal(built.init.keepalive, true);
  }

  for (const cacheMode of ['default', 'no-store', 'reload', 'no-cache', 'force-cache', 'only-if-cached']) {
    const built = buildRequestInit({
      method: 'GET',
      url: 'https://example.com/cache',
      webOptions: { cache: cacheMode },
    });
    assert.equal(built.init.cache, cacheMode);
  }

  const propfind = buildRequestInit({
    method: 'GET',
    customMethod: 'PROPFIND',
    url: 'https://example.com/dav',
  });
  assert.equal(propfind.method, 'PROPFIND');

  for (const forbidden of ['CONNECT', 'TRACE', 'TRACK']) {
    assert.throws(
      () => buildRequestInit({ customMethod: forbidden, url: 'https://example.com/' }),
      (err) => err.code === HttpStatus.InvalidArg,
    );
  }
});

test('buildMultipartBody keeps the bytes of every part', async () => {
  const binary = new Uint8Array([0x89, 0x50, 0x4e, 0x47]);
  const blobPart = new Blob(['blob-text'], { type: 'text/plain' });

  // Values arrive byte for byte, also without a file name or type.
  const raw = new Uint8Array([0xff, 0xfe, 0x00, 0x80, 0x0a]);
  const plain = buildMultipartBody([
    { name: 'raw', source: { tag: 'Bytes', value: raw } },
    { name: 'text', source: { tag: 'Bytes', value: new TextEncoder().encode('a\nb') } },
    { name: 'doc', filename: 'doc.txt', source: blobPart },
  ]);
  const boundary = plain.contentType.split('boundary=')[1];
  const latin1 = Buffer.from(await plain.body.arrayBuffer()).toString('latin1');
  assert.ok(latin1.includes(`name="raw"\r\n\r\n\xff\xfe\x00\x80\n\r\n--${boundary}`));
  assert.ok(latin1.includes('name="text"\r\n\r\na\nb\r\n'));
  assert.ok(latin1.includes('filename="doc.txt"\r\n\r\nblob-text\r\n'));
  for (const bad of ['', 'a"b', 'a\r\nX: y', 'ä', 'x'.repeat(71)]) {
    assert.throws(() => buildMultipartBody([], bad), (err) => err.code === HttpStatus.InvalidArg);
  }

  // Explicit boundary + custom per-part headers: segmented Blob
  const blobRes = buildMultipartBody(
    [
      {
        name: 'meta',
        contentType: 'application/json',
        headers: [{ name: 'X-Part', value: 'v1' }],
        source: { tag: 'Bytes', value: new TextEncoder().encode('{"ok":true}') },
      },
      {
        name: 'bin',
        filename: 'data.bin',
        contentType: 'application/octet-stream',
        source: { tag: 'Bytes', value: binary },
      },
    ],
    'NvTestBoundary42',
  );
  assert.ok(blobRes.body instanceof Blob);
  assert.equal(blobRes.contentType, 'multipart/form-data; boundary=NvTestBoundary42');
  const text = await blobRes.body.text();
  assert.ok(text.includes('--NvTestBoundary42\r\n'));
  assert.ok(text.includes('X-Part: v1\r\n'));
  assert.ok(text.includes('{"ok":true}'));
  assert.ok(text.includes('filename="data.bin"'));
  assert.ok(text.includes('--NvTestBoundary42--\r\n'));

  // File path source rejected cleanly on Web
  assert.throws(
    () => buildMultipartBody([{ name: 'f', source: { tag: 'File', path: '/etc/passwd' } }]),
    (err) => err.code === HttpStatus.Unsupported,
  );
});

test('sendBrowserHttp streams response, preserves headers, captures metrics, and enforces byte cap', async () => {
  const payload = new TextEncoder().encode('hello nativeview');
  const mockPerf = {
    now: () => 250,
    getEntriesByName: (name) => [
      {
        name,
        startTime: 200,
        duration: 50,
        domainLookupStart: 202,
        domainLookupEnd: 205,
        connectStart: 205,
        connectEnd: 215,
        secureConnectionStart: 210,
        requestStart: 215,
        responseStart: 235,
        responseEnd: 250,
        nextHopProtocol: 'h2',
        transferSize: 120,
        encodedBodySize: 16,
        decodedBodySize: 16,
      },
    ],
  };

  const mockFetch = async (url, init) => {
    assert.equal(url, 'https://example.com/ping');
    assert.equal(init.method, 'POST');
    assert.equal(init.redirect, 'manual');
    return new Response(payload, {
      status: 201,
      headers: { 'x-test': 'ok', 'content-type': 'text/plain' },
    });
  };

  const { promise } = sendBrowserHttp(
    {
      method: 'POST',
      url: 'https://example.com/ping',
      headers: [{ name: 'X-Req', value: '1' }],
      body: new Uint8Array([1, 2, 3]),
      followRedirects: false,
    },
    mockFetch,
    mockPerf,
  );
  const resp = await promise;
  assert.equal(resp.status, 201);
  assert.equal(new TextDecoder().decode(resp.body), 'hello nativeview');
  assert.ok(resp.headers.some((h) => h.name.toLowerCase() === 'x-test' && h.value === 'ok'));
  assert.equal(resp.protocol, HttpProtocolCode.Http2);
  assert.equal(resp.metrics.dnsMs, 3);
  assert.equal(resp.metrics.connectMs, 5);
  assert.equal(resp.metrics.tlsMs, 5);
  assert.equal(resp.metrics.ttfbMs, 20);
  assert.equal(resp.metrics.responseReadMs, 15);
  assert.equal(resp.metrics.fromCache, false);

  // Streaming byte cap rejection
  const bigStream = new ReadableStream({
    start(ctrl) {
      ctrl.enqueue(new Uint8Array(64));
      ctrl.enqueue(new Uint8Array(64));
      ctrl.close();
    },
  });
  const bigFetch = async () => new Response(bigStream, { status: 200 });
  const capped = sendBrowserHttp(
    { method: 'GET', url: 'https://example.com/big', maxResponseBytes: 100 },
    bigFetch,
  );
  await assert.rejects(capped.promise, (err) => err.code === HttpStatus.IoError);
});

test('sendBrowserHttp supports cooperative cancellation via AbortController', async () => {
  const hangingFetch = (_url, init) =>
    new Promise((_resolve, reject) => {
      init.signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')));
    });
  const call = sendBrowserHttp(
    { method: 'GET', url: 'https://example.com/slow', timeoutMs: 30_000 },
    hangingFetch,
  );
  call.cancel();
  await assert.rejects(call.promise, (err) => err.code === HttpStatus.Cancelled);
});

test('sendBrowserHttp preserves duplicate headers via Headers.append and allows HEAD/204/304 with huge Content-Length', async () => {
  let seenHeaders = null;
  const mockFetch = async (_url, init) => {
    seenHeaders = init.headers;
    assert.ok(init.headers instanceof Headers, 'request headers must use Headers instance');
    return new Response(null, {
      status: 200,
      headers: { 'content-length': '999999999' },
    });
  };

  const { promise } = sendBrowserHttp(
    {
      method: 'HEAD',
      url: 'https://example.com/huge-file.bin',
      headers: [
        { name: 'X-Multi', value: 'one' },
        { name: 'X-Multi', value: 'two' },
      ],
      maxResponseBytes: 128,
    },
    mockFetch,
  );
  const resp = await promise;
  assert.equal(resp.status, 200);
  assert.equal(resp.body.byteLength, 0);
  assert.equal(seenHeaders.get('x-multi'), 'one, two');

  const notModifiedFetch = async () =>
    new Response(null, {
      status: 304,
      headers: { 'content-length': '999999999' },
    });
  const nm = await sendBrowserHttp(
    { method: 'GET', url: 'https://example.com/cached', maxResponseBytes: 128 },
    notModifiedFetch,
  ).promise;
  assert.equal(nm.status, 304);
  assert.equal(nm.body.byteLength, 0);
});

test('sendBrowserHttp handles opaqueredirect cleanly when followRedirects is false', async () => {
  const opaqueFetch = async () => ({
    type: 'opaqueredirect',
    status: 0,
    url: '',
    headers: new Headers(),
    body: null,
  });
  const resp = await sendBrowserHttp(
    { method: 'GET', url: 'https://example.com/redir', followRedirects: false },
    opaqueFetch,
  ).promise;
  assert.equal(resp.status, 302);
  assert.equal(resp.body.byteLength, 0);
  assert.equal(resp.finalUrl, 'https://example.com/redir');
});

test('sendBrowserHttp gives up when no data arrives within readTimeoutMs', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const hangs = (signal) =>
    new Promise((_, reject) => signal.addEventListener('abort', () => reject(new Error('aborted'))));
  const beforeHead = sendBrowserHttp({ url: 'https://example.com/', readTimeoutMs: 50 }, (_u, init) => hangs(init.signal));
  const inBody = sendBrowserHttp({ url: 'https://example.com/', readTimeoutMs: 50 }, async (_u, init) => {
    let reads = 0;
    const read = async () => ((reads += 1) === 1 ? { done: false, value: new Uint8Array(1) } : hangs(init.signal));
    return { status: 200, headers: new Headers(), body: { getReader: () => ({ read, cancel: async () => {} }) } };
  });
  for (const call of [beforeHead, inBody]) {
    const failed = assert.rejects(call.promise, (err) => err.code === HttpStatus.IoError);
    await new Promise(setImmediate);
    t.mock.timers.tick(60);
    await failed;
  }
});

test('sendBrowserHttp with keepChunks=true preserves raw stream chunks with zero JS concat copies', async () => {
  const c1 = new Uint8Array([1, 2, 3, 4]);
  const c2 = new Uint8Array([5, 6, 7, 8]);
  const c3 = new Uint8Array([9, 10]);
  const chunks = [c1, c2, c3];
  const mockFetch = async (url) => {
    let idx = 0;
    return {
      status: 200,
      type: 'basic',
      url,
      headers: new Headers(),
      body: {
        getReader: () => ({
          async read() {
            return idx < chunks.length
              ? { done: false, value: chunks[idx++] }
              : { done: true, value: undefined };
          },
          async cancel() {},
        }),
      },
    };
  };

  const origSet = Uint8Array.prototype.set;
  let chunkSetCalls = 0;
  Uint8Array.prototype.set = function (src, off) {
    if (src === c1 || src === c2 || src === c3) chunkSetCalls += 1;
    return origSet.call(this, src, off);
  };
  try {
    const resp = await sendBrowserHttp(
      { method: 'GET', url: 'https://example.com/chunked' },
      mockFetch,
      null,
      true,
    ).promise;
    assert.equal(chunkSetCalls, 0, 'keepChunks=true must perform 0 JS chunk concat copies');
    assert.equal(resp.bodyBytes, 10);
    assert.equal(resp.bodyChunks?.length, 3);
    assert.strictEqual(resp.bodyChunks?.[0], c1);
    assert.strictEqual(resp.bodyChunks?.[1], c2);
    assert.strictEqual(resp.bodyChunks?.[2], c3);

    const concatResp = await sendBrowserHttp(
      { method: 'GET', url: 'https://example.com/chunked' },
      mockFetch,
      null,
      false,
    ).promise;
    assert.equal(chunkSetCalls, 3, 'keepChunks=false concatenates all 3 chunks');
    assert.equal(concatResp.body.byteLength, 10);
  } finally {
    Uint8Array.prototype.set = origSet;
  }
});

test('sendBrowserHttp cancels and releases reader lock on mid-stream read error', async () => {
  let cancelled = 0;
  let released = 0;
  let reads = 0;
  const mockFetch = async (url) => ({
    status: 200,
    type: 'basic',
    url,
    headers: new Headers(),
    body: {
      getReader: () => ({
        async read() {
          reads += 1;
          if (reads === 1) return { done: false, value: new Uint8Array([1, 2, 3]) };
          throw new Error('network reset mid-stream');
        },
        async cancel() {
          cancelled += 1;
        },
        releaseLock() {
          released += 1;
        },
      }),
    },
  });

  await assert.rejects(
    sendBrowserHttp({ method: 'GET', url: 'https://example.com/reset' }, mockFetch, null, true).promise,
    (err) => err.code === HttpStatus.IoError,
  );
  assert.equal(cancelled, 1, 'reader.cancel() must be invoked on mid-stream error');
  assert.equal(released, 1, 'reader.releaseLock() must always be invoked in finally');
});
