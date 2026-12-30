import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { once } from 'node:events';
import { test } from 'node:test';
import { HttpStatus, sendBrowserBeacon, sendBrowserHttp } from './fetch.js';
import { openBrowserStream } from './stream.js';
import { fetchWithRedirects, nvHttpBrowserFetch } from './transport.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { BrowserTransferManager, TransferStateCode } from './transfer.js';

const url = 'https://a.test/dir/sub/start?old';
const strict = { url, schemePolicy: 'HttpsOnly' };
const follow = (maxHops) => ({ tag: 'Follow', maxHops });
const manual = { tag: 'Manual' };
const redirect = (location, status = 302, body = null) =>
  new Response(body, { status, headers: location === null ? {} : { Location: location } });
const opaque = () => ({ status: 0, headers: new Headers(), type: 'opaqueredirect', url: '', body: null });
const ok = () => new Response('ok');
// A discarded redirect must never wait for the body, even if the server would leave it open.
const discardOnly = (cancel) => new ReadableStream({
  pull(controller) { controller.error(new Error('read the body of a discarded redirect')); },
  cancel,
}, { highWaterMark: 0 });
const { InvalidArg, PermissionDenied, IoError, Codec } = HttpStatus;

async function exchange(stream, request, fetchImpl) {
  if (!stream) return sendBrowserHttp(request, fetchImpl, null).promise;
  let head;
  const bytes = [];
  const closed = [];
  const controller = openBrowserStream(request, {
    onHead: (h) => { assert.equal(head, undefined); head = h; },
    onChunk: (chunk) => bytes.push(...chunk),
    onClosed: (code) => closed.push(code),
  }, { fetchImpl, perfImpl: null });
  await controller.done;
  assert.equal(closed.length, 1);
  if (closed[0] !== HttpStatus.Ok) {
    assert.equal(head, undefined);
    assert.deepEqual(bytes, []);
    throw Object.assign(new Error('stream failed'), { code: closed[0] });
  }
  return { ...head, body: Uint8Array.from(bytes) };
}

for (const stream of [false, true]) {
  const name = stream ? 'stream' : 'buffered';
  const send = (request, fetchImpl) => exchange(stream, request, fetchImpl);

  test(name + ' checks the scheme before dispatch, on each Location and on the returned URL', async () => {
    let calls = 0;
    for (const target of ['http://a.test/', 'http://127.0.0.1/', 'data:,hello', 'javascript:void(0)', 'file:///tmp']) {
      const fetchImpl = async () => { calls++; return ok(); };
      await assert.rejects(send({ ...strict, url: target }, fetchImpl), { code: PermissionDenied });
      assert.equal(calls, 0);
      await assert.rejects(send(strict, async () => ({ ...opaque(), type: 'basic', status: 204, url: target })),
        { code: PermissionDenied });
    }
    for (const [location, code] of [
      ['http://other.test/', PermissionDenied], ['javascript:x', PermissionDenied],
      ['data:,x', PermissionDenied], ['file:///tmp', PermissionDenied],
      [null, Codec], ['', Codec], ['   ', Codec], ['/a, /b', Codec], ['//user:pass@b.test/', InvalidArg],
      ['https://[bad', InvalidArg], ['//bad host', InvalidArg], ['//b.test:0/', InvalidArg],
      ['//b.test:/', InvalidArg], ['///b.test/', InvalidArg], ['bad path', InvalidArg],
      ['\\evil', InvalidArg], ['https:///path', InvalidArg], ['/x'.repeat(NvHttpPolicy.maxUrlBytes), InvalidArg],
    ]) {
      let count = 0;
      await assert.rejects(send(strict, async () => ++count === 1 ? redirect(location) : ok()), { code }, String(location));
      assert.equal(count, 1);
    }
    await assert.rejects(send(strict, async () => ({ ...opaque(), type: 'basic', status: 204, redirected: true, url })),
      { code: PermissionDenied });
    await assert.rejects(send({ url }, async () => ({ ...opaque(), type: 'basic', status: 204, url: 'https://b.test/' })),
      { code: IoError });
  });

  test(name + ' distinguishes manual responses, opaque redirects and a zero-hop budget', async () => {
    for (const opts of [{ followRedirects: false }, { redirectPolicyOverride: manual }]) {
      const res = await send({ ...strict, ...opts }, async () => redirect('http://other.test/', 307, 'body'));
      assert.equal(res.status, 307);
      assert.equal(res.finalUrl, url);
      assert.equal(new TextDecoder().decode(res.body), 'body');
      await assert.rejects(send({ ...strict, ...opts }, opaque), { code: PermissionDenied });
    }
    await assert.rejects(send({ url }, opaque), { code: IoError });
    await assert.rejects(send(strict, opaque), { code: PermissionDenied });
    for (const result of [opaque, () => redirect(null), () => redirect('/later')]) {
      await assert.rejects(send({ url, redirectPolicyOverride: follow(0) }, result), { code: IoError });
    }
    for (const status of [300, 304, 305, 306, 309]) {
      assert.equal((await send(strict, () => redirect('http://ignored.test/', status))).status, status);
    }
  });

  test(name + ' counts exactly the followed hops, cancels discarded bodies and detects loops', async () => {
    for (const limit of [0, 1, 2, NvHttpPolicy.maxRedirects + 1]) {
      for (const complete of [false, true]) {
        let calls = 0;
        let cancelled = 0;
        const request = { ...strict, followRedirects: false, redirectPolicyOverride: follow(limit) };
        const result = send(request, async () => {
          if (++calls === limit + 1 && complete) return ok();
          return redirect('#loop', 308, discardOnly(() => { cancelled++; }));
        });
        if (complete) assert.equal((await result).status, 200);
        else await assert.rejects(result, { code: IoError });
        assert.equal(calls, limit + 1);
        assert.equal(cancelled, complete ? limit : limit + 1);
      }
    }
  });

  test(name + ' rewrites only the required methods, reuses the body and strips secrets on origin changes', async () => {
    const sensitive = ['Authorization', 'CookIE', 'Proxy-Authorization', 'Range', 'If-Range', 'If-None-Match', 'If-Modified-Since', 'If-Match', 'If-Unmodified-Since'];
    const entity = ['Content-Type', 'Content-Encoding', 'Content-Language', 'Content-Location', 'Content-Length'];
    const headers = [...sensitive, ...entity, 'X-Ordinary'].map((name) => ({ name, value: 'v' }));
    for (const status of [301, 302, 303, 307, 308]) {
      for (const method of ['GET', 'HEAD', 'POST', 'PUT', 'PATCH', 'DELETE']) {
        const body = ['GET', 'HEAD'].includes(method) ? undefined : new Uint8Array([5, 6, 7]);
        const request = { ...strict, method, headers, body, webOptions: { credentials: 'include' } };
        const calls = [];
        const locations = ['.././next?x=1#fragment', '?y=2', '//a.test:8443/end', 'https://a.test/back'];
        const result = await send(request, async (target, init) => {
          calls.push({ target, ...init, headers: new Headers(init.headers) });
          return locations.length ? redirect(locations.shift(), status) : ok();
        });
        assert.deepEqual(calls.map((c) => c.target), [url, 'https://a.test/dir/next?x=1',
          'https://a.test/dir/next?y=2', 'https://a.test:8443/end', 'https://a.test/back']);
        assert.equal(result.finalUrl, 'https://a.test/back');
        for (const [i, hop] of calls.entries()) {
          const rewritten = i > 0 && (status === 303 || (status <= 302 && method === 'POST'));
          assert.equal(hop.redirect, 'manual');
          assert.equal(hop.method, rewritten && method !== 'HEAD' ? 'GET' : method);
          assert.equal(hop.body, rewritten ? undefined : body);
          assert.equal(hop.signal, calls[0].signal);
          assert.equal(hop.credentials, i >= 3 ? 'omit' : 'include');
          for (const key of sensitive) assert.equal(hop.headers.has(key), i < 3, key);
          for (const key of entity) assert.equal(hop.headers.has(key), !rewritten, key);
          assert.equal(hop.headers.get('x-ordinary'), 'v');
        }
      }
    }
  });
}

test('loopback HTTP is allowed only for literal loopback hosts under HttpsOrLoopbackHttp', async () => {
  const valid = ['localhost', '127.23.1.2', '[::1]', '[::ffff:127.0.0.2]'];
  for (const host of [...valid, '127.1', '0x7f000001', 'localhost.example', '127.0.0.1.example', '[::2]']) {
    let calls = 0;
    const call = sendBrowserHttp({ url, schemePolicy: 'HttpsOrLoopbackHttp' }, async () =>
      ++calls === 1 ? redirect('http://' + host + '/') : ok());
    if (!valid.includes(host)) await assert.rejects(call.promise, { code: PermissionDenied });
    else assert.equal((await call.promise).status, 200);
  }
});

test('one AbortSignal and total deadline cover every request, including a late redirect reply', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  for (const timeout of [false, true]) {
    const first = Promise.withResolvers();
    const second = Promise.withResolvers();
    const signals = [];
    let cancelled = 0;
    const call = sendBrowserHttp({ url, timeoutMs: 100, readTimeoutMs: 75 }, async (_url, init) => {
      signals.push(init.signal);
      return signals.length === 1 ? first.promise : second.promise;
    });
    t.mock.timers.tick(60);
    first.resolve(redirect('/step'));
    await new Promise(setImmediate);
    assert.equal(signals.length, 2);
    assert.equal(signals[0], signals[1]);
    t.mock.timers.tick(30);
    assert.equal(signals[0].aborted, false);
    if (timeout) t.mock.timers.tick(11);
    else call.cancel();
    assert.equal(signals[0].aborted, true);
    second.resolve(redirect('/late', 302, discardOnly(() => { cancelled++; })));
    await assert.rejects(call.promise, { code: timeout ? IoError : HttpStatus.Cancelled });
    assert.equal(cancelled, 1);
    assert.equal(signals.length, 2);
  }
});

test('a cancelled stream ignores late redirects without emitting a head or a second close', async () => {
  const calls = [];
  const events = [];
  const answer = Promise.withResolvers();
  const stream = openBrowserStream({ url }, {
    onHead() { events.push('head'); }, onChunk() { events.push('chunk'); }, onClosed(code) { events.push(code); },
  }, { fetchImpl: async (target) => {
    calls.push(target);
    return calls.length === 1 ? redirect('/next') : answer.promise;
  } });
  await new Promise(setImmediate);
  stream.cancel();
  answer.resolve(redirect('/late'));
  await stream.done;
  await new Promise(setImmediate);
  assert.deepEqual(events, [HttpStatus.Cancelled]);
  assert.deepEqual(calls, [url, 'https://a.test/next']);
});

test('a push stream cannot be replayed, even if an older browser collected it into a Blob', async () => {
  for (const streamsUploads of [true, false]) {
    for (const status of [303, 307, 308]) {
      const calls = [];
      const closed = [];
      const stream = openBrowserStream({ url, method: 'PUT', bodySource: { tag: 'Stream' } }, {
        onHead() {}, onChunk() {}, onClosed(code) { closed.push(code); },
      }, { streamsUploads, fetchImpl: async (target, init) => {
        calls.push({ target, ...init });
        return calls.length === 1 ? redirect('/done', status) : ok();
      } });
      await stream.writeChunk(new Uint8Array([1]), true);
      await stream.done;
      assert.deepEqual(closed, [status === 303 ? HttpStatus.Ok : InvalidArg]);
      assert.equal(calls.length, status === 303 ? 2 : 1);
      if (status === 303) {
        assert.equal(calls[1].method, 'GET');
        assert.equal(calls[1].duplex, undefined);
        assert.equal(calls[1].body, undefined);
      }
    }
  }
});

test('foreground downloads and beacons cannot bypass session rules', async () => {
  let calls = 0;
  const manager = new BrowserTransferManager({ fetchImpl: async () => ++calls === 1 ? redirect('http://other.test/') : ok() });
  manager.openSession(9n, { backgroundId: null, omitCredentials: false, schemePolicy: 'HttpsOnly', redirectPolicy: follow(1) });
  const id = manager.startDownload(9n, { url, destPath: 'file' });
  await manager.waitForTransfer(id);
  assert.equal(manager.listTransfers(9n)[0].state, TransferStateCode.Failed);
  assert.equal(calls, 1);
  const sent = sendBrowserBeacon(strict, {
    preferNavigatorBeacon: true, beaconImpl: () => { throw new Error('uncontrolled redirect'); },
    fetchImpl: async (_url, init) => { calls++; assert.equal(init.redirect, 'manual'); return ok(); },
  });
  assert.equal(sent, true);
  assert.equal(calls, 2);
});

test('real Fetch follows a visible loopback Location only within the configured budget', async (t) => {
  const hits = [];
  const server = createServer(async (req, res) => {
    const parts = [];
    for await (const chunk of req) parts.push(chunk);
    hits.push([req.url, req.method, ...Buffer.concat(parts)]);
    if (req.url === '/to') res.end(req.method);
    else res.writeHead(302, { Location: '../to' }).end('ignored');
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => server.close());
  const target = 'http://127.0.0.1:' + server.address().port + '/dir/start';
  const request = { url: target, method: 'POST', body: new Uint8Array([2]), redirectPolicyOverride: follow(1) };
  assert.equal(new TextDecoder().decode((await sendBrowserHttp(request).promise).body), 'GET');
  await assert.rejects(sendBrowserHttp({ ...request, redirectPolicyOverride: follow(0) }).promise, { code: IoError });
  assert.deepEqual(hits, [['/dir/start', 'POST', 2], ['/to', 'GET'], ['/dir/start', 'POST', 2]]);
});

test('invalid budgets and ambiguous request bodies fail before dispatch', async () => {
  let calls = 0;
  for (const options of [
    ...[-1, 0.5, 2 ** 32, Infinity, NaN].map((n) => ({ redirectPolicyOverride: follow(n) })),
    { body: new Uint8Array([1]), bodySource: { tag: 'Empty' } },
    { bodySource: { tag: 'Stream' } },
    { url: 'https://a.test/\r\n' },
  ]) {
    await assert.rejects(sendBrowserHttp({ url, method: 'PUT', ...options }, async () => {
      calls++;
      return ok();
    }).promise, { code: InvalidArg });
  }
  assert.equal(calls, 0);
});

test('manual streams keep a visible redirect body and do not replay opaque bodies', async () => {
  const request = { url, followRedirects: false };
  const response = await exchange(true, request, opaque);
  assert.equal(response.status, 302);
  assert.deepEqual(response.headers, []);
  assert.equal(response.body.length, 0);
});

test('buffered cancellation interrupts a synthetic response stream after the final hop', { timeout: 5000 }, async () => {
  const reading = Promise.withResolvers();
  let cancelled = 0;
  let calls = 0;
  const call = sendBrowserHttp({ url }, async () => {
    if (++calls === 1) return redirect('/next');
    return new Response(new ReadableStream({
      pull() { reading.resolve(); },
      cancel() { cancelled++; },
    }, { highWaterMark: 0 }));
  });
  await reading.promise;
  call.cancel();
  await assert.rejects(call.promise, { code: HttpStatus.Cancelled });
  assert.equal(cancelled, 1);
});

test('checkedUrl never falls back to globalThis.location.href and Location trims HTTP tab OWS', async () => {
  const prevDesc = Object.getOwnPropertyDescriptor(globalThis, 'location');
  Object.defineProperty(globalThis, 'location', {
    value: { href: url },
    configurable: true,
    writable: true,
  });
  try {
    // Direct relative URL must reject even when globalThis.location.href is present.
    await assert.rejects(
      sendBrowserHttp({ url: '/dir/sub/start?old' }, async () => ok()).promise,
      { code: InvalidArg },
    );
    // Relative res.url must reject instead of resolving against location.href to match targetUrl.
    await assert.rejects(
      sendBrowserHttp({ url }, async () => ({
        status: 200,
        type: 'basic',
        redirected: false,
        url: '/dir/sub/start?old',
        headers: new Headers(),
        body: null,
      })).promise,
      { code: InvalidArg },
    );
    // Relative response.url in background fetch must also reject rather than resolve against location.href.
    const bgReg = {
      id: 'app\u001frel',
      downloaded: 0,
      downloadTotal: 1,
      result: 'success',
      failureReason: '',
      abort: async () => true,
      matchAll: async () => [{
        request: { url },
        responseReady: Promise.resolve({
          ok: true, status: 200, type: 'basic', redirected: false, url: '/dir/sub/start?old',
          body: null, arrayBuffer: async () => new Uint8Array([1]).buffer,
        }),
      }],
    };
    const mgr = new BrowserTransferManager({
      serviceWorker: {
        getRegistration: async () => ({
          backgroundFetch: {
            fetch: async () => bgReg,
            get: async () => bgReg,
            getIds: async () => ['app\u001frel'],
          },
        }),
      },
    });
    mgr.openSession(1n, { omitCredentials: false, backgroundId: 'app', schemePolicy: 'HttpsOnly' });
    await mgr.syncBackgroundTransfers(1n);
    await mgr.waitForTransfer('rel');
    assert.equal(mgr.listTransfers(1n)[0].state, TransferStateCode.Failed);
  } finally {
    if (prevDesc) Object.defineProperty(globalThis, 'location', prevDesc);
    else delete globalThis.location;
  }

  // Tab OWS around Location matches Rust resolve_redirect; tab-only fails Codec; interior tab fails InvalidArg.
  const seen = [];
  const res = await sendBrowserHttp({ url }, async (target) => {
    seen.push(target);
    if (seen.length === 1) {
      return {
        status: 302,
        type: 'basic',
        redirected: false,
        url: target,
        headers: { get: (k) => (k.toLowerCase() === 'location' ? '\t/next\t ' : null) },
        body: null,
      };
    }
    return ok();
  }).promise;
  assert.equal(res.status, 200);
  assert.deepEqual(seen, [url, 'https://a.test/next']);

  for (const [loc, code] of [['\t \t', Codec], ['/a\t/b', InvalidArg]]) {
    await assert.rejects(
      sendBrowserHttp({ url }, async (target) => ({
        status: 302,
        type: 'basic',
        redirected: false,
        url: target,
        headers: { get: (k) => (k.toLowerCase() === 'location' ? loc : null) },
        body: null,
      })).promise,
      { code },
    );
  }
});

test('fetchWithRedirects normalizes lowercase methods and nvHttpBrowserFetch copies SharedArrayBuffer body views', async () => {
  // Lowercase post on 301/302 must rewrite to GET and strip body + entity headers.
  for (const status of [301, 302]) {
    const calls = [];
    const { res } = await fetchWithRedirects({
      targetUrl: url,
      init: { method: 'post', body: new Uint8Array([1, 2]), headers: { 'content-type': 'text/plain' } },
      schemePolicy: 'HttpsOnly',
      followRedirects: true,
      maxRedirects: 2,
      maxUrlBytes: NvHttpPolicy.maxUrlBytes,
    }, async (target, init) => {
      calls.push({ target, method: init.method, body: init.body, ct: new Headers(init.headers).get('content-type') });
      return calls.length === 1 ? redirect('/done', status) : ok();
    });
    assert.equal(res.status, 200);
    assert.equal(calls[1].method, 'GET');
    assert.equal(calls[1].body, undefined);
    assert.equal(calls[1].ct, null);
  }
  // Lowercase head on 303 must NOT rewrite to GET.
  const headCalls = [];
  await fetchWithRedirects({
    targetUrl: url,
    init: { method: 'head', headers: {} },
    schemePolicy: 'HttpsOnly',
    followRedirects: true,
    maxRedirects: 2,
    maxUrlBytes: NvHttpPolicy.maxUrlBytes,
  }, async (_target, init) => {
    headCalls.push(init.method);
    return headCalls.length === 1 ? redirect('/done', 303) : ok();
  });
  assert.equal(headCalls[1].toUpperCase(), 'HEAD');

  // SharedArrayBuffer-backed memory must copy into a regular ArrayBuffer view; ArrayBuffer borrows zero-copy.
  const origFetch = globalThis.fetch;
  try {
    for (const shared of [true, false]) {
      const buf = shared ? new SharedArrayBuffer(16) : new ArrayBuffer(16);
      new Uint8Array(buf).set([9, 8, 7, 6], 4);
      let seenBody = null;
      globalThis.fetch = async (_u, init) => {
        seenBody = init.body;
        return ok();
      };
      const done = Promise.withResolvers();
      nvHttpBrowserFetch(
        'POST', url, [], [], { buffer: buf }, 4, 4,
        5000, 0, 1024, NvHttpPolicy.maxUrlBytes, 'HttpsOnly', 2, true,
        '', '', '', '', '', '', false,
        (success, value) => done.resolve({ success, value }),
      );
      const outcome = await done.promise;
      assert.equal(outcome.success, true);
      assert.ok(seenBody instanceof Uint8Array);
      assert.ok(seenBody.buffer instanceof ArrayBuffer, 'fetch body must be backed by a non-shared ArrayBuffer');
      assert.deepEqual(Array.from(seenBody), [9, 8, 7, 6]);
      if (!shared) assert.strictEqual(seenBody.buffer, buf);
    }
  } finally {
    globalThis.fetch = origFetch;
  }
});
