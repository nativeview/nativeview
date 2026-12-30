/** What Chrome really does with redirects, `no-cors`, beacons and background fetches. */
import test, { before, after } from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import https from 'node:https';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { HttpStatus } from '../../web/js/transport.js';
import { TransferStateCode } from '../../web/js/transfer.js';
import { chromeFor, serveModule, withPage } from './support/chrome.mjs';

const { InvalidArg, IoError, PermissionDenied, Unsupported } = HttpStatus;
const { Completed, Failed } = TransferStateCode;

const PAGE = `<!doctype html><meta charset="utf-8"><title>HttpClient in Chrome</title><script type="module">
  import * as api from '/http/js/web.js';
  import { decodeFetchId } from '/http/web/js/background.js';
  const load = (options) => api.loadHttpWasm(fetch('/http.wasm'), null, undefined, options);
  const [normal, navigatorFirst] = await Promise.all([load({}), load({ preferNavigatorBeacon: true })]);
  const { client } = normal;
  const text = (bytes) => new TextDecoder().decode(bytes);
  const request = ({ body = '', web = null, ...options }) => ({
    method: api.HttpMethod.Get, headers: [], body: new TextEncoder().encode(body), bodySource: null, followRedirects: true,
    timeoutMs: 5000, connectTimeoutMs: 0, readTimeoutMs: 0, maxResponseBytes: 0, sessionId: 0n, customMethod: null,
    redirectPolicyOverride: null, cachePolicyOverride: null,
    webOptions: web && { credentials: 0, mode: 0, referrerPolicy: null, integrity: null, priority: 0, keepalive: false, ...web },
    ...options,
  });
  const session = (options, { client } = normal) => options === null ? 0n : client.createSession({
    engine: api.HttpEngine.Platform, ssrfPolicy: api.HttpSsrfPolicy.AllowAll, schemePolicy: api.HttpSchemePolicy.HttpAndHttps,
    tls: { minVersion: api.HttpTlsVersion.Tls12, maxVersion: api.HttpTlsVersion.Tls13, spkiSha256Pins: [], extraCaPem: [], clientIdentity: null },
    proxy: { tag: 'System' },
    cache: { policy: api.HttpCachePolicy.UseProtocol, memoryCapacityBytes: 0n, diskCapacityBytes: 0n, diskPath: null },
    cookies: { mode: api.HttpCookieMode.SharedWithWebView, storagePath: null },
    constraints: { allowsCellular: true, allowsExpensive: true, allowsConstrained: true, waitsForConnectivity: false },
    redirectPolicy: { tag: 'Follow', maxHops: 5 }, defaultHeaders: [], userAgent: null,
    tracePropagation: api.HttpTracePropagation.Disabled, backgroundSessionId: null, ...options,
  });
  const failure = (error) => { if (error.code === undefined) throw error; return { code: error.code }; };

  window.tracing = { tracePropagation: api.HttpTracePropagation.W3cTraceContext };
  window.send = (options, own = null) => client.sendWithSession(session(own), request(options)).then(
    ({ status, body, finalUrl, headers }) => ({ status, body: text(body), finalUrl, headers: headers.length }), failure);

  window.stream = async (options, own = null) => {
    const listening = new AbortController();
    const seen = { status: null, body: '', finalUrl: null };
    let id;
    const reading = [
      (async () => { for await (const e of client.responseHead(listening.signal)) if (e.streamId === id) Object.assign(seen, { status: e.head.status, finalUrl: e.head.finalUrl, headers: e.head.headers.length }); })(),
      (async () => { for await (const e of client.streamChunk(listening.signal)) if (e.streamId === id) seen.body += text(e.chunk); })(),
    ].map((loop) => loop.catch(() => {}));
    const closed = (async () => { for await (const e of client.streamClosed(listening.signal)) if (e.streamId === id) return e.status; })();
    try { id = client.openStream(session(own), request(options), 65536); } catch (error) { listening.abort(); return failure(error); }
    const status = await closed;
    listening.abort();
    await Promise.all(reading);
    return status === 0 ? seen : { code: status };
  };

  window.push = (options) => {
    try {
      const id = client.openStream(0n, request({ ...options, method: api.HttpMethod.Post, bodySource: { tag: 'Stream' } }), 65536);
      client.cancelStream(id);
      return { opened: true };
    } catch (error) { return failure(error); }
  };

  window.beacon = (options, own = null, first = false) => {
    const target = first ? navigatorFirst : normal;
    try { return target.client.sendBeacon(session(own, target), request({ method: api.HttpMethod.Post, ...options })); } catch (error) { return failure(error); }
  };

  const transfer = { transferId: 'one', headers: [], conflictPolicy: api.HttpConflictPolicy.Overwrite, constraints: null, timeoutMs: 5000, mode: { tag: 'Foreground' } };
  const outcome = async (id, { transfers } = normal) => {
    await transfers.waitForTransfer(id);
    const { state, statusCode, errorMessage } = transfers.transfers.get(id).info;
    const bytes = transfers.getDownloadedBytes(id);
    return { state, statusCode, errorMessage, body: bytes && text(bytes) };
  };
  window.download = (url, own = null) => outcome(client.startDownload(session(own), { ...transfer, transferId: null, url, method: api.HttpMethod.Get, destPath: 'f', expectedSha256: null }));
  window.upload = (url, own = null) => outcome(client.startUpload(session(own), { ...transfer, transferId: null, url, method: api.HttpMethod.Post, body: { tag: 'Bytes', value: new Uint8Array([1]) } }));

  const backgroundMode = { tag: 'Background', value: {} };
  const ready = async () => {
    await navigator.serviceWorker.register('/worker.js');
    await navigator.serviceWorker.ready;
    if (!await normal.transfers.resolveBackgroundFetch()) throw new Error('Background Fetch unavailable');
  };
  window.restrictedUpload = async (url) => {
    await ready();
    const sid = session({ backgroundSessionId: 'restricted', schemePolicy: api.HttpSchemePolicy.HttpsOnly });
    const id = client.startUpload(sid, {
      ...transfer, timeoutMs: 0, transferId: null, url, method: api.HttpMethod.Post, mode: backgroundMode,
      headers: [{ name: 'X-Api-Key', value: 'private' }],
      body: { tag: 'Bytes', value: new TextEncoder().encode('payload') },
    });
    const done = await outcome(id);
    return { ...done, handedOff: !!normal.transfers.transfers.get(id).bgReg };
  };

  window.reportAborted = new Promise((resolve) => {
    navigator.serviceWorker.addEventListener('message', (e) => resolve(e.data), { once: true });
  });
  window.report = async (cancel) => {
    await ready();
    const { backgroundFetch } = await navigator.serviceWorker.ready;
    const sid = session({ backgroundSessionId: 'reports' });
    const found = client.listTransfers(sid).map((t) => t.transferId);
    const id = client.startUpload(sid, {
      ...transfer, transferId: 'report-42', url: location.origin + '/held', method: api.HttpMethod.Post,
      mode: backgroundMode, timeoutMs: 0, body: { tag: 'Bytes', value: new TextEncoder().encode('report') },
    });
    if (cancel === 'now') client.cancelTransfer(id);
    await normal.transfers.waitForTransfer(id);
    const [active] = await backgroundFetch.getIds();
    if (cancel === 'attached') client.cancelTransfer(id);
    return { found, id, active, state: client.listTransfers(sid)[0].state };
  };
  window.reportRegistered = async (id) => !!await (await navigator.serviceWorker.ready).backgroundFetch.get(id);

  window.timedDownload = async () => {
    await ready();
    const sid = session({ backgroundSessionId: 'timed' });
    const id = client.startDownload(sid, {
      ...transfer, timeoutMs: 300, method: api.HttpMethod.Get, mode: backgroundMode,
      url: location.origin + '/held', destPath: 'stalled.bin', expectedSha256: null,
    });
    const done = await outcome(id);
    return { ...done, registered: await (await navigator.serviceWorker.ready).backgroundFetch.getIds() };
  };

  window.autoDownload = async (destPath) => {
    await ready();
    const sid = session({ backgroundSessionId: 'auto' });
    const { transfers } = normal;
    await transfers.syncBackgroundTransfers(sid);
    const found = client.listTransfers(sid).map((t) => t.transferId);
    const id = client.startDownload(sid, {
      ...transfer, timeoutMs: 0, transferId: null, method: api.HttpMethod.Get, mode: backgroundMode,
      url: location.origin + '/held', destPath, expectedSha256: null,
    });
    await transfers.waitForTransfer(id);
    const files = client.listTransfers(sid).map((t) => [t.transferId, t.destPath]);
    return { found, id, files, handedOff: !!transfers.transfers.get(id).bgReg };
  };

  window.background = async (transferId, url = null, digest = null, headers = []) => {
    await ready();
    const { transfers } = normal;
    transfers.openSession(77n, { omitCredentials: false, backgroundId: 'app' });
    const { backgroundFetch } = await navigator.serviceWorker.ready;
    const plans = (await backgroundFetch.getIds()).map((id) => decodeFetchId('app', id));
    const active = await transfers.syncBackgroundTransfers(77n);
    const found = active.filter((t) => transfers.transfers.get(t.transferId).bgReg).map((t) => ({
      id: t.transferId, url: t.url, destPath: t.destPath,
      checksum: Array.from(plans.find((plan) => plan.transferId === t.transferId).expectedSha256 ?? []),
    }));
    if (url) transfers.startDownload(77n, { transferId, url, headers, destPath: transferId + '.bin', expectedSha256: digest && Uint8Array.from(digest), mode: backgroundMode });
    await transfers.waitForTransfer(transferId);
    if (transfers.transfers.get(transferId).bgReg) return { found, isInBackground: true };
    return { found, isInBackground: false, done: await outcome(transferId) };
  };
  window.__harnessReady = true;
</script>`;

/** Everything the servers were asked, in order: `[server, method, path, body, Sec-Fetch-Mode]`. */
let hits = [];
let reportArrived;
/** Where the header `Authorization` arrived, as `server path`. */
let trusted = [];
let traces = [];
let plaintextRequests = 0;
let apiKeys = [];
let chromeBin = null;
const servers = {};
const at = {};

function answer(name) {
  return async (req, res) => {
    const url = new URL(req.url, 'http://x');
    if (name === 'page' && serveModule(url.pathname, res, PAGE)) return;
    if (name === 'page' && url.pathname === '/worker.js') {
      res.writeHead(200, { 'Content-Type': 'text/javascript' }).end(`
        addEventListener('fetch', () => {});
        addEventListener('backgroundfetchabort', (event) => {
          event.waitUntil(clients.matchAll({ includeUncontrolled: true }).then((pages) => {
            for (const page of pages) page.postMessage(event.registration.id);
          }));
        });
      `);
      return;
    }
    if (name === 'other') plaintextRequests++; // Count even a CORS preflight.
    if (req.headers['x-api-key']) apiKeys.push([name, req.headers['x-api-key']]);
    const parts = [];
    for await (const part of req) parts.push(part);
    if (url.pathname === '/favicon.ico') { res.writeHead(404).end(); return; }
    const allowed = { 'Access-Control-Allow-Origin': '*', 'Access-Control-Allow-Headers': '*', 'Access-Control-Allow-Methods': '*' };
    if (req.method === 'OPTIONS') { res.writeHead(204, allowed).end(); return; }
    hits.push([name, req.method, url.pathname, Buffer.concat(parts).toString(), req.headers['sec-fetch-mode']]);
    if (url.pathname === '/held' && req.method === 'POST') reportArrived.resolve();
    if (url.pathname === '/trace') traces.push(req.headers.traceparent);
    if (req.headers.authorization) trusted.push(`${name} ${url.pathname}`);
    const status = Number(url.searchParams.get('status') ?? 302);
    if (url.pathname === '/redirect') res.writeHead(status, { ...allowed, Location: url.searchParams.get('to') }).end();
    // No CORS headers: only a `no-cors` request gets through.
    else if (url.pathname === '/closed') res.end('secret');
    else if (url.pathname === '/cached') res.writeHead(200, { 'Cache-Control': 'max-age=600' }).end('stored');
    else if (url.pathname === '/held' && req.method === 'POST' && hits.length > 1) res.end('duplicate');
    else if (url.pathname === '/held') res.writeHead(200, allowed).write('con');
    else res.writeHead(200, allowed).end(`${name} got ${req.method}`);
  };
}

before(async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'nv-http-cert-'));
  try {
    const [key, cert] = [path.join(dir, 'key.pem'), path.join(dir, 'cert.pem')];
    execFileSync('openssl', ['req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1', '-nodes', '-days', '2',
      '-subj', '/CN=127.0.0.1', '-addext', 'subjectAltName=IP:127.0.0.1', '-keyout', key, '-out', cert], { stdio: 'ignore' });
    servers.secure = https.createServer({ key: fs.readFileSync(key), cert: fs.readFileSync(cert) }, answer('secure'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
  servers.page = http.createServer(answer('page'));
  servers.other = http.createServer(answer('other'));
  for (const [name, server] of Object.entries(servers)) {
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    at[name] = `${name === 'secure' ? 'https' : 'http'}://127.0.0.1:${server.address().port}`;
  }
});
after(() => {
  for (const server of Object.values(servers)) {
    server.closeAllConnections();
    server.close();
  }
});

const redirect = (from, to, status = 302) => `${at[from]}/redirect?status=${status}&to=${encodeURIComponent(to)}`;
const json = JSON.stringify;
const seen = () => hits.map(([server, method, pathname]) => `${server} ${method} ${pathname}`);
const HttpsOnly = 0;
const HttpsOrLoopbackHttp = 2;
const follow = (maxHops) => ({ tag: 'Follow', maxHops });
const noCors = { mode: 1 };

/** Runs `use` in a fresh Chrome that accepts the certificate of the `secure` server. */
const inChrome = (name, use) => test(name, { timeout: 60_000 }, async (t) => {
  chromeBin ??= chromeFor(t);
  if (!chromeBin) return;
  hits = [];
  await withPage(chromeBin, `${at.page}/`, use, ['--ignore-certificate-errors']);
});

/** Waits for a request that nobody reports back to the page. */
async function delivered(count) {
  for (let i = 0; i < 200 && hits.length < count; i++) await new Promise((r) => setTimeout(r, 10));
}

inChrome('Chrome follows redirects of a request without rules, and refuses them when a rule depends on the hops', async ({ run }) => {
  for (const how of ['send', 'stream']) {
    const call = async (options, own = null) => {
      hits = [];
      return run(`${how}(${json(options)}, ${json(own)})`);
    };
    const arrived = (server, method = 'GET') => [200, `${server} got ${method}`, `${at[server]}/target`];
    const fields = ({ status, body, finalUrl }) => [status, body, finalUrl];

    // The default: within the origin, to another one, and to a relative target.
    for (const own of [null, {}]) {
      for (const [from, to, server] of [
        ['page', '/target', 'page'], ['page', `${at.other}/target`, 'other'], ['other', '/target', 'other'],
        ['page', redirect('other', `${at.page}/target`), 'page'],
      ]) {
        assert.deepEqual(fields(await call({ url: redirect(from, to) }, own)), arrived(server), `${how} ${from} ${to}`);
      }
    }
    const post = { method: 1, body: 'data', headers: [{ name: 'Content-Type', value: 'text/plain' }] };
    assert.deepEqual(fields(await call({ ...post, url: redirect('page', '/target') })), arrived('page', 'GET'));
    assert.deepEqual(fields(await call({ ...post, url: redirect('page', `${at.other}/target`, 307) })), arrived('other', 'POST'));
    assert.deepEqual(hits.map((hit) => hit[3]), ['data', 'data'], 'the body goes along');
    const headers = [{ name: 'Authorization', value: 'secret' }];
    for (const [to, places] of [['/target', ['page /redirect', 'page /target']], [`${at.other}/target`, ['page /redirect']]]) {
      trusted = [];
      assert.equal((await call({ url: redirect('page', to), headers })).status, 200);
      assert.deepEqual(trusted, places, 'the browser drops credentials when the origin changes');
    }

    // Rules that need the hops. The target must never hear of the request.
    const local = redirect('page', '/target');
    for (const [options, own, code] of [
      [{ url: redirect('secure', `${at.other}/target`) }, { schemePolicy: HttpsOnly }, PermissionDenied],
      [{ url: redirect('secure', '/target') }, { schemePolicy: HttpsOnly }, PermissionDenied],
      [{ url: redirect('secure', '/target'), followRedirects: false }, { schemePolicy: HttpsOnly }, PermissionDenied],
      [{ url: local }, { schemePolicy: HttpsOrLoopbackHttp }, PermissionDenied],
      [{ url: local }, { redirectPolicy: follow(4) }, Unsupported],
      [{ url: local, redirectPolicyOverride: follow(5) }, null, Unsupported],
      [{ url: local, redirectPolicyOverride: follow(0) }, null, IoError],
    ]) {
      assert.deepEqual(await call(options, own), { code }, `${how} ${json(options)} ${json(own)}`);
      assert.equal(hits.length, 1, json(seen()));
    }
    for (const [options, own] of [[{ followRedirects: false }, null], [{}, { redirectPolicy: { tag: 'Manual' } }]]) {
      assert.deepEqual(fields(await call({ url: local, ...options }, own)), [302, '', local]);
      assert.deepEqual(seen(), ['page GET /redirect']);
    }
    // Without a redirect the restricted session works.
    assert.deepEqual(fields(await call({ url: `${at.secure}/target` }, { schemePolicy: HttpsOnly })), arrived('secure'));
    assert.deepEqual(await call({ url: `${at.other}/target` }, { schemePolicy: HttpsOnly }), { code: PermissionDenied });
    assert.equal(hits.length, 0);
  }
});

inChrome('downloads follow redirects in Chrome like requests, and uploads do not', async ({ run }) => {
  const transfer = (kind, url, own = null) => run(`${kind}(${json(url)}, ${json(own)})`);
  for (const [to, body] of [['/target', 'page got GET'], [`${at.other}/target`, 'other got GET']]) {
    const done = await transfer('download', redirect('page', to));
    assert.deepEqual([done.state, done.statusCode, done.body], [Completed, 200, body]);
  }
  hits = [];
  const refused = await transfer('download', redirect('secure', `${at.other}/target`), { schemePolicy: HttpsOnly });
  assert.deepEqual([refused.state, refused.body], [Failed, null]);
  assert.match(refused.errorMessage, /scheme policy/);
  const sent = await transfer('upload', redirect('page', '/target'));
  assert.equal(sent.state, Failed);
  assert.deepEqual(seen(), ['secure GET /redirect', 'page POST /redirect']);
});

inChrome('HttpsOnly background uploads stop before a 307 can send headers or a body over HTTP', async ({ run, cdp }) => {
  await cdp.send('Browser.grantPermissions', { origin: at.page, permissions: ['backgroundFetch'] });
  plaintextRequests = 0;
  apiKeys = [];
  const url = redirect('secure', at.other + '/target', 307);
  const done = await run('restrictedUpload(' + json(url) + ')');
  assert.equal(done.handedOff, false);
  assert.equal(done.state, Failed);
  assert.match(done.errorMessage, /scheme policy/);
  assert.deepEqual(hits, [['secure', 'POST', '/redirect', 'payload', 'cors']]);
  assert.deepEqual(apiKeys, [['secure', 'private']]);
  assert.equal(plaintextRequests, 0);
});

inChrome('no-cors refuses a pushed upload before Chrome opens the stream', async ({ run }) => {
  const options = { url: at.other + '/closed', web: noCors };
  assert.deepEqual(await run('push(' + json(options) + ')'), { code: InvalidArg });
  assert.deepEqual(hits, []);
});

inChrome('no-cors fails before Chrome can silently discard a header', async ({ run }) => {
  for (const how of ['send', 'stream', 'beacon']) {
    for (const [name, value] of [['Authorization', 'Bearer x'], ['X-Api-Key', 'secret'], ['Content-Type', 'application/json']]) {
      const options = { url: at.other + '/closed', web: noCors, headers: [{ name, value }] };
      assert.deepEqual(await run(how + '(' + json(options) + ')'), { code: InvalidArg }, how + ' ' + name);
    }
  }
  assert.deepEqual(hits, []);
});

inChrome('W3C tracing omits traceparent for no-cors requests, streams and beacons', async ({ run }) => {
  const url = at.page + '/trace';
  const options = json({ url, web: noCors });
  traces = [];
  const results = [];
  for (const how of ['send', 'stream', 'beacon']) {
    const result = await run(how + '(' + options + ', tracing)');
    results.push(result.status ?? result);
  }
  assert.deepEqual(results, [200, 200, true]);
  await delivered(3);
  assert.deepEqual(hits.map((hit) => [hit[1], hit[4]]), [['GET', 'no-cors'], ['GET', 'no-cors'], ['POST', 'no-cors']]);
  assert.deepEqual(traces, [undefined, undefined, undefined]);
  assert.equal((await run('send(' + json({ url }) + ', tracing)')).status, 200);
  assert.match(traces[3], /^00-[0-9a-f]{32}-[0-9a-f]{16}-01$/);
  for (const key of ['headers', 'defaultHeaders']) {
    const trace = [{ name: 'TraceParent', value: 'explicit' }];
    const own = key === 'headers' ? {} : { defaultHeaders: trace };
    const req = { url, web: noCors, headers: key === 'headers' ? trace : [] };
    assert.deepEqual(await run('send(' + json(req) + ', {...tracing, ...' + json(own) + '})'), { code: InvalidArg });
  }
  assert.equal(traces.length, 4);
});

inChrome('no-cors hides only cross-origin responses in Chrome', async ({ run }) => {
  const url = `${at.other}/closed`;
  assert.deepEqual(await run(`send(${json({ url })})`), { code: IoError }, 'CORS protects the answer');
  for (const how of ['send', 'stream']) {
    const local = { url: at.page + '/target', web: noCors, headers: [{ name: 'Accept', value: 'text/plain' }] };
    const visible = await run(how + '(' + json(local) + ')');
    assert.deepEqual([visible.status, visible.body, visible.finalUrl], [200, 'page got GET', local.url]);
    assert.ok(visible.headers > 0);
    for (const [target, count] of [[url, 1], [redirect('page', url), 2]]) {
      hits = [];
      const res = await run(`${how}(${json({ url: target, web: noCors })})`);
      assert.deepEqual([res.status, res.body, res.headers, res.finalUrl], [0, '', 0, target]);
      assert.deepEqual(seen().at(-1), 'other GET /closed');
      assert.equal(hits.length, count);
      assert.equal(hits[0][4], 'no-cors');
    }
    hits = [];
    for (const [options, own, code] of [
      [{ url: `${at.secure}/closed` }, { schemePolicy: HttpsOnly }, PermissionDenied],
      [{ url }, { schemePolicy: HttpsOrLoopbackHttp }, PermissionDenied],
      [{ url, followRedirects: false }, null, Unsupported],
      [{ url }, { redirectPolicy: follow(2) }, Unsupported],
      [{ url, method: 2 }, null, InvalidArg],
    ]) {
      assert.deepEqual(await run(`${how}(${json({ ...options, web: noCors })}, ${json(own)})`), { code });
    }
    assert.deepEqual(seen(), [], 'nothing was sent');
  }
});

inChrome('a beacon that Chrome accepted arrives', async ({ run }) => {
  const url = `${at.other}/closed`;
  const beacon = async (options, own = null, navigatorFirst = false) => {
    hits = [];
    const accepted = await run(`beacon(${json({ url, body: 'bye', ...options })}, ${json(own)}, ${navigatorFirst})`);
    if (accepted === true) await delivered(1);
    return accepted;
  };
  assert.equal(await beacon({ web: noCors }), true);
  assert.deepEqual(hits, [['other', 'POST', '/closed', 'bye', 'no-cors']]);
  assert.equal(await beacon({ url: redirect('page', url, 307), web: noCors }), true);
  await delivered(2);
  assert.deepEqual(hits.map((hit) => [hit[0], hit[3]]), [['page', 'bye'], ['other', 'bye']]);

  for (const [options, own, code] of [
    [{ web: noCors, url: `${at.secure}/closed` }, { schemePolicy: HttpsOnly }, PermissionDenied],
    [{ web: noCors, followRedirects: false }, null, Unsupported],
  ]) {
    assert.deepEqual(await beacon(options, own), { code });
  }
  // `fetch` sends a plain beacon with CORS and `navigator.sendBeacon` without, which tells them apart.
  for (const own of [null, {}]) {
    assert.equal(await beacon({}, own), true);
    assert.deepEqual(hits, [['other', 'POST', '/closed', 'bye', 'cors']]);
    assert.equal(await beacon({}, own, true), true);
    assert.deepEqual(hits, [['other', 'POST', '/closed', 'bye', 'no-cors']], 'preferNavigatorBeacon has an effect');
  }
  assert.equal(await beacon({ url: `${at.secure}/closed` }, { schemePolicy: HttpsOnly }, true), true);
  assert.deepEqual(hits, [['secure', 'POST', '/closed', 'bye', 'cors']], 'fetch keeps the scheme policy');
});

inChrome('Chrome answers from its cache alone when asked to', async ({ run }) => {
  const request = { url: `${at.page}/cached`, cachePolicyOverride: 3 };
  for (const how of ['send', 'stream']) {
    hits = [];
    const url = `${at.page}/cached?${how}`;
    const call = (options) => run(`${how}(${json({ ...request, url, ...options })})`);
    assert.deepEqual(await call({}), { code: Unsupported });
    assert.deepEqual(hits, [], 'a miss does not touch the network');
    assert.equal((await call({ cachePolicyOverride: null })).body, 'stored');
    assert.equal((await call({})).body, 'stored');
    assert.equal((await call({ web: { mode: 0 } })).body, 'stored');
    assert.equal(hits.length, 1);
  }
});

inChrome('a background download with a deadline times out while the server holds the body open', async ({ run, cdp }) => {
  await cdp.send('Browser.grantPermissions', { origin: at.page, permissions: ['backgroundFetch'] });
  const result = await run('timedDownload()');
  assert.equal(result.state, Failed);
  assert.match(result.errorMessage, /timeout/i);
  assert.deepEqual(result.registered, []);
  assert.deepEqual(seen(), ['page GET /held']);
});

for (const cancel of ['now', 'attached']) {
  inChrome('a reloaded WASM client cancels the original POST ' + cancel + ' without sending it twice', async ({ run, open, cdp }) => {
    await cdp.send('Browser.grantPermissions', { origin: at.page, permissions: ['backgroundFetch'] });
    reportArrived = Promise.withResolvers();
    const first = await run('report(null)');
    assert.equal(first.id, 'report-42');
    assert.ok(first.active);
    await reportArrived.promise;
    assert.deepEqual(seen(), ['page POST /held']);
    await open(at.page + '/?reloaded');
    const again = await run('report(' + json(cancel) + ')');
    assert.deepEqual(again.found, []);
    assert.equal(again.id, first.id);
    assert.deepEqual(seen(), ['page POST /held']);
    assert.equal(again.state, TransferStateCode.Cancelled);
    assert.equal(await run('reportRegistered(' + json(first.active) + ')'), false);
    assert.equal(await run('reportAborted'), first.active);
    assert.deepEqual(seen(), ['page POST /held']);
  });
}

inChrome('a fresh WASM instance gives its first download a different ID from the restored one', async ({ run, open, cdp }) => {
  await cdp.send('Browser.grantPermissions', { origin: at.page, permissions: ['backgroundFetch'] });
  const first = await run("autoDownload('first.bin')");
  assert.equal(first.handedOff, true);
  assert.deepEqual(first.found, []);
  await open(at.page + '/?new-page');
  const second = await run("autoDownload('second.bin')");
  assert.deepEqual(second.found, [first.id]);
  assert.notEqual(second.id, first.id);
  for (const id of [first.id, second.id]) assert.match(id, /^dl-[0-9a-f]{32}$/);
  assert.deepEqual(second.files, [[first.id, 'first.bin'], [second.id, 'second.bin']]);
});

inChrome('Chrome gives a reloaded page its background download with the checksum, and gets no credentials', async ({ run, open, cdp }) => {
  await cdp.send('Browser.grantPermissions', { origin: at.page, permissions: ['backgroundFetch'] });
  const url = `${at.page}/held`;
  const checksum = Array.from({ length: 32 }, (_, i) => i * 8);
  assert.deepEqual(await run(`background('kept', ${json(url)}, ${json(checksum)})`), { found: [], isInBackground: true });
  await open(`${at.page}/?reloaded`);
  // Chrome starts the download when it likes, so its end is left to `background.test.mjs`.
  assert.deepEqual(await run(`background('kept')`), {
    found: [{ id: 'kept', url, destPath: 'kept.bin', checksum }], isInBackground: true,
  });

  for (const name of ['Authorization', 'Cookie', 'Proxy-Authorization', 'If-None-Match']) {
    const headers = [{ name, value: 'secret' }];
    const own = await run(`background(${json(name)}, ${json(`${at.page}/target`)}, null, ${json(headers)})`);
    assert.equal(own.isInBackground, false, name);
    assert.deepEqual(own.done, { state: Completed, statusCode: 200, errorMessage: null, body: 'page got GET' });
  }
});
