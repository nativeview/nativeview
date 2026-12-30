import assert from 'node:assert/strict';
import { test } from 'node:test';

import { HttpStatus, sendBrowserBeacon } from './fetch.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';

const url = 'https://a.test/beacon';
const { InvalidArg, PermissionDenied, Unsupported } = HttpStatus;

/** Counts what goes out. Like in a browser, `no-cors` is only sent when Fetch may follow redirects. */
function network(answer = () => new Response(null, { status: 204 })) {
  const sent = [];
  const beacons = [];
  return {
    sent,
    beacons,
    options: {
      fetchImpl: async (target, init) => {
        if (init.mode === 'no-cors' && init.redirect !== 'follow') throw new TypeError('Failed to fetch');
        sent.push({ url: target, ...init });
        return answer();
      },
      beaconImpl: (target, data) => {
        beacons.push({ url: target, data });
        return true;
      },
    },
  };
}

test('a beacon is a bounded keepalive request whose answer nobody waits for', async () => {
  let cancelled = 0;
  const { sent, beacons, options } = network(() => ({ body: { cancel: async () => { cancelled += 1; } } }));
  const body = new Uint8Array(NvHttpPolicy.maxBeaconBytes);
  assert.equal(sendBrowserBeacon({ url, headers: [{ name: 'X-Auth', value: 'tok' }], body }, options), true);
  await new Promise(setImmediate);
  assert.equal(sent.length, 1);
  assert.deepEqual([sent[0].url, sent[0].method, sent[0].keepalive], [url, 'POST', true]);
  assert.equal(sent[0].headers.get('x-auth'), 'tok');
  assert.equal(cancelled, 1, 'the answer is discarded');
  assert.equal(beacons.length, 0);

  // A page that is going away rejects the pending call; that is not an error.
  assert.equal(sendBrowserBeacon({ url }, { fetchImpl: async () => { throw new Error('page unloading'); } }), true);
  await new Promise(setImmediate);

  const tooLarge = new Uint8Array(NvHttpPolicy.maxBeaconBytes + 1);
  assert.throws(() => sendBrowserBeacon({ url, body: tooLarge }, options), { code: InvalidArg });
  assert.throws(() => sendBrowserBeacon({ url }, { fetchImpl: null, beaconImpl: null }), { code: Unsupported });
  assert.equal(sent.length, 1);
});

test('a beacon takes one inline body', () => {
  const { sent, options } = network();
  for (const bodySource of [{ tag: 'Empty' }, { tag: 'Bytes', value: new Uint8Array([2]) }]) {
    assert.throws(() => sendBrowserBeacon({ url, body: new Uint8Array([1]), bodySource }, options), { code: InvalidArg });
  }
  assert.throws(() => sendBrowserBeacon({ url, bodySource: { tag: 'Stream' } }, options), { code: InvalidArg });
  assert.equal(sent.length, 0);
  // The wire form always has a `body`, which is empty beside a `bodySource`.
  const bodySource = { tag: 'Bytes', value: new Uint8Array([9]) };
  assert.equal(sendBrowserBeacon({ url, body: new Uint8Array(0), bodySource }, options), true);
  assert.deepEqual([...sent[0].body], [9]);
});

test('navigator.sendBeacon takes over when fetch is missing or fails at once', () => {
  const request = { url, headers: [{ name: 'Content-Type', value: 'text/plain' }], body: new TextEncoder().encode('bye') };
  for (const fetchImpl of [null, () => { throw new Error('fetch is gone'); }]) {
    const { beacons, options } = network();
    assert.equal(sendBrowserBeacon(request, { ...options, fetchImpl }), true);
    assert.equal(beacons[0].url, url);
    assert.ok(beacons[0].data instanceof Blob);
    assert.equal(beacons[0].data.type, 'text/plain');
  }
});

test('preferNavigatorBeacon reaches navigator.sendBeacon with the request that the generated clients build', async () => {
  // `followRedirects` is a plain boolean on the wire, and absent options arrive as `null`.
  const generated = {
    url, method: 'POST', customMethod: null, headers: [], body: new Uint8Array([1]), bodySource: null,
    timeoutMs: 0, readTimeoutMs: 0, maxResponseBytes: 0, schemePolicy: 'HttpAndHttps', followRedirects: true,
    redirectPolicyOverride: null, cachePolicyOverride: null, webOptions: null,
  };
  for (const request of [generated, { url, body: new Uint8Array([1]) }]) {
    const { sent, beacons, options } = network();
    assert.equal(sendBrowserBeacon(request, { ...options, preferNavigatorBeacon: true }), true);
    assert.deepEqual([beacons.length, sent.length], [1, 0]);
  }
});

test('navigator.sendBeacon never replaces a request that it cannot express', () => {
  const contentType = (name, value) => ({ name, value });
  for (const extra of [
    { headers: [contentType('Content-Type', 'text/plain'), contentType('content-type', 'application/json')] },
    { headers: [{ name: 'X-Auth', value: 'tok' }] },
    { method: 'PUT' },
    { followRedirects: false },
    { redirectPolicyOverride: { tag: 'Manual' } },
    { redirectPolicyOverride: { tag: 'Follow', maxHops: 1 } },
    { schemePolicy: 'HttpsOnly' },
    { cachePolicyOverride: 0 },
    { cachePolicyOverride: 'no-store' },
    { webOptions: { cache: 'no-store' } },
    { webOptions: { priority: 'high' } },
    { webOptions: { priority: 0 } },
    { webOptions: { credentials: 'omit' } },
    { webOptions: { mode: 'no-cors' } },
    { webOptions: { referrerPolicy: 'no-referrer' } },
  ]) {
    const { sent, beacons, options } = network();
    assert.equal(sendBrowserBeacon({ url, ...extra }, { ...options, preferNavigatorBeacon: true }), true);
    assert.deepEqual([beacons.length, sent.length], [0, 1], JSON.stringify(extra));
    // Without `fetch` there is nothing left that would respect the setting.
    assert.throws(() => sendBrowserBeacon({ url, ...extra }, { ...options, fetchImpl: null }), { code: Unsupported });
    assert.equal(beacons.length, 0, JSON.stringify(extra));
  }
});

test('an accepted no-cors beacon is really sent, and one that could not be sent is refused', async () => {
  const webOptions = { mode: 'no-cors' };
  const { sent, options } = network(() => ({ type: 'opaque', status: 0, url: '', headers: new Headers(), body: null }));
  const body = new Uint8Array([7]);
  assert.equal(sendBrowserBeacon({ url, body, webOptions }, options), true);
  assert.equal(sendBrowserBeacon({ url, body, followRedirects: true, webOptions: { mode: 1 } }, options), true);
  await new Promise(setImmediate);
  assert.deepEqual(sent.map((s) => [s.mode, s.redirect, ...s.body]), [['no-cors', 'follow', 7], ['no-cors', 'follow', 7]]);

  for (const [extra, code] of [
    [{ schemePolicy: 'HttpsOnly' }, PermissionDenied],
    [{ schemePolicy: 'HttpsOrLoopbackHttp' }, PermissionDenied],
    [{ followRedirects: false }, Unsupported],
    [{ redirectPolicyOverride: { tag: 'Manual' } }, Unsupported],
    [{ redirectPolicyOverride: { tag: 'Follow', maxHops: 3 } }, Unsupported],
    [{ method: 'PUT' }, InvalidArg],
  ]) {
    assert.throws(() => sendBrowserBeacon({ url, body, webOptions, ...extra }, options), { code }, JSON.stringify(extra));
  }
  assert.equal(sent.length, 2);
});

test('a beacon obeys the scheme policy', () => {
  const { sent, beacons, options } = network();
  const request = { url: 'http://a.test/', schemePolicy: 'HttpsOnly' };
  assert.throws(() => sendBrowserBeacon(request, { ...options, preferNavigatorBeacon: true }), { code: PermissionDenied });
  assert.equal(sendBrowserBeacon({ url, schemePolicy: 'HttpsOnly' }, options), true);
  assert.deepEqual([sent.length, sent[0].redirect, beacons.length], [1, 'manual', 0]);
});
