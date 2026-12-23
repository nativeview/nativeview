import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  HttpStatus,
  resolveRequestBounds,
  resolveStreamAndTransferBounds,
  sendBrowserBeacon,
  sendBrowserHttp,
  validateBrowserUrl,
} from './fetch.js';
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

test('resolveRequestBounds clamps to single-sourced NvHttpPolicy ceilings', () => {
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
});

test('sendBrowserHttp streams response, preserves headers, and enforces byte cap', async () => {
  const payload = new TextEncoder().encode('hello nativeview');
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
  );
  const resp = await promise;
  assert.equal(resp.status, 201);
  assert.equal(new TextDecoder().decode(resp.body), 'hello nativeview');
  assert.ok(resp.headers.some((h) => h.name.toLowerCase() === 'x-test' && h.value === 'ok'));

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

  // 304 Not Modified with large Content-Length must also succeed without rejecting.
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

test('sendBrowserBeacon and resolveStreamAndTransferBounds enforce NvHttpPolicy ceilings', () => {
  const bounds = resolveStreamAndTransferBounds();
  assert.equal(bounds.progressMinIntervalMs, NvHttpPolicy.progressMinIntervalMs);
  assert.equal(bounds.progressMinBytesDelta, NvHttpPolicy.progressMinBytesDelta);
  assert.equal(bounds.defaultStreamReadCredits, NvHttpPolicy.defaultStreamReadCredits);
  assert.equal(bounds.maxBeaconBytes, NvHttpPolicy.maxBeaconBytes);

  let sent = null;
  const ok = sendBrowserBeacon(
    'https://example.com/beacon',
    new Uint8Array([1, 2, 3]),
    'application/octet-stream',
    (url, data) => {
      sent = { url, data };
      return true;
    },
  );
  assert.equal(ok, true);
  assert.equal(sent.url, 'https://example.com/beacon');

  assert.throws(
    () =>
      sendBrowserBeacon(
        'https://example.com/beacon',
        new Uint8Array(NvHttpPolicy.maxBeaconBytes + 1),
        undefined,
        () => true,
      ),
    (err) => err && err.code === HttpStatus.InvalidArg,
  );
});
