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
import { backgroundScenarios, blockReader, denyLocks, serveWorker } from './support/background.mjs';
import { chromeFor, serveModule, withPage } from './support/chrome.mjs';

const { InvalidArg, IoError, PermissionDenied, Unsupported } = HttpStatus;
const { Completed, Failed } = TransferStateCode;

const PAGE = `<!doctype html><meta charset="utf-8"><title>HttpClient in Chrome</title><script type="module">
  import * as api from '/http/js/web.js';
  import { decodeFetchId } from '/http/web/js/plan.js';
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

  ${backgroundScenarios}
  window.__harnessReady = true;
</script>`;

/** Everything the servers were asked, in order: `[server, method, path, body, Sec-Fetch-Mode]`. */
let hits = [];
let reportArrived;
let retention;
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
    if (name === 'page' && serveWorker(url, res, retention)) return;
    if (name === 'other') plaintextRequests++; // Count even a CORS preflight.
    if (req.headers['x-api-key']) apiKeys.push([name, req.headers['x-api-key']]);
    const parts = [];
    for await (const part of req) parts.push(part);
    if (url.pathname === '/favicon.ico') { res.writeHead(404).end(); return; }
    const allowed = { 'Access-Control-Allow-Origin': '*', 'Access-Control-Allow-Headers': '*', 'Access-Control-Allow-Methods': '*' };
    if (req.method === 'OPTIONS') { res.writeHead(204, allowed).end(); return; }
    hits.push([name, req.method, url.pathname, Buffer.concat(parts).toString(), req.headers['sec-fetch-mode']]);
    if (url.pathname === '/gate') return reportArrived.resolve(res);
    if (url.pathname === '/held' && req.method === 'POST') reportArrived?.resolve();
    if (url.pathname === '/trace') traces.push(req.headers.traceparent);
    if (req.headers.authorization) trusted.push(`${name} ${url.pathname}`);
    const status = Number(url.searchParams.get('status') ?? 302);
    if (url.pathname === '/redirect') res.writeHead(status, { ...allowed, Location: url.searchParams.get('to') }).end();
    // No CORS headers: only a `no-cors` request gets through.
    else if (url.pathname === '/closed') res.end('secret');
    else if (url.pathname === '/cached') res.writeHead(200, { 'Cache-Control': 'max-age=600' }).end('stored');
    else if (url.pathname === '/held' && req.method === 'POST' &&
        (hits.length > 1 || hits.at(-1)[3] === 'second')) res.end('received');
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
const grant = (cdp) => cdp.send('Browser.grantPermissions', { origin: at.page, permissions: ['backgroundFetch'] });
const json = JSON.stringify;
const seen = () => hits.map(([server, method, pathname]) => `${server} ${method} ${pathname}`);
const HttpsOnly = 0;
const HttpsOrLoopbackHttp = 2;
const follow = (maxHops) => ({ tag: 'Follow', maxHops });
const noCors = { mode: 1 };

/** Runs `use` in a fresh Chrome that accepts the certificate of the `secure` server. */
const inChrome = (name, use, { blockCookies = false, timeout = 60_000 } = {}) => test(name, { timeout }, async (t) => {
  chromeBin ??= chromeFor(t);
  if (!chromeBin) return;
  hits = [];
  const args = ['--ignore-certificate-errors'];
  if (blockCookies) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'nv-http-profile-'));
    t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
    fs.mkdirSync(path.join(dir, 'Default'));
    fs.writeFileSync(path.join(dir, 'Default/Preferences'), JSON.stringify({
      profile: { default_content_setting_values: { cookies: 2 } },
    }));
    args.push('--user-data-dir=' + dir);
  }
  await withPage(chromeBin, `${at.page}/`, (page) => use(page, t), args);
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
  await grant(cdp);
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
  await grant(cdp);
  const result = await run('timedDownload()');
  assert.equal(result.state, Failed);
  assert.match(result.errorMessage, /timeout/i);
  assert.deepEqual(result.registered, []);
  assert.deepEqual(seen(), ['page GET /held']);
});

for (const cancel of ['now', 'attached']) {
  inChrome('a reloaded WASM client cancels the original POST ' + cancel + ' without sending it twice', async ({ run, open, cdp }) => {
    await grant(cdp);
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
  await grant(cdp);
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
  await grant(cdp);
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

const complete = (upload, delegated = false) => ({
  state: Completed, statusCode: 200, errorMessage: null, body: upload ? null : 'page got GET', delegated,
});

for (const blocked of [false, true]) {
  inChrome(blocked ? 'blocked site data allows a background upload and a foreground download'
    : 'an installing worker leaves both background directions in the page', async ({ run, cdp }) => {
    if (blocked) {
      const probe = await run('navigator.serviceWorker.getRegistration().then(() => null, (e) => e.name)');
      assert.match(probe, /NotSupportedError|SecurityError/);
    } else {
      await grant(cdp);
      assert.equal(await run("navigator.serviceWorker.register('/installing.js').then((r) => !r.active && !!r.installing)"), true);
    }
    await run('openReports(false)');
    assert.deepEqual(await run("startReport('up')"), complete(true));
    assert.deepEqual(await run(`startReport('down', { upload: false, foreground: ${blocked} })`), complete(false));
    assert.deepEqual(seen(), ['page POST /target', 'page GET /target']);
  }, { blockCookies: blocked });
}

for (const restart of [false, true]) {
  inChrome(restart ? 'cancel then immediately restart the same WASM upload ID'
    : 'a second WASM upload in the same page survives Chrome refusing delegation', async ({ run, cdp }) => {
    await grant(cdp);
    await run('openReports()');
    const first = await run("startReport('first', { path: '/held' })");
    assert.equal(first.delegated, true);
    assert.equal(first.state, TransferStateCode.Running);
    const next = restart
      ? "cancelReport('first'); startReport('first', { path: '/held', payload: 'second' })"
      : "startReport('second')";
    assert.deepEqual(await run(next), complete(true));
    assert.deepEqual(hits.filter((hit) => hit[3] === 'second').map((hit) => hit[2]), [restart ? '/held' : '/target']);
    if (!restart) await run("cancelReport('first')");
  });
}

inChrome('the worker retains ten consecutive real Background Fetch responses for the WASM client', async ({ run, open, cdp }) => {
  await grant(cdp);
  const expected = [];
  for (let i = 0; i < 10; i++) {
    // Chrome limits repeat delegations within one page. Require real registrations on every iteration.
    if (i) await open(at.page + '/?round=' + i);
    await run('openReports()');
    const upload = i % 2 === 0;
    const id = 'round-' + i;
    const start = await run(`startReport('${id}', { upload: ${upload} })`);
    assert.equal(start.delegated, true, json({ id, start }));
    const done = await run(`finishReport('${id}')`);
    assert.deepEqual(done, complete(upload, true), id + ' ' + json(done));
    expected.push([upload ? 'POST' : 'GET', '/target', upload ? id : '']);
    assert.deepEqual(hits.map((hit) => hit.slice(1, 4)), expected);
  }
}, { timeout: 360_000 });

inChrome('a WASM upload survives Chrome rejecting Web Locks in the page and worker', async ({ run, cdp }) => {
  await grant(cdp);
  const done = await run(`(async () => {
    ${denyLocks}
    await navigator.serviceWorker.register('/worker.js?denied', { type: 'module' });
    await navigator.serviceWorker.ready;
    await openReports(false);
    await startReport('denied');
    return finishReport('denied');
  })()`);
  assert.deepEqual(done, complete(true, true));
  assert.deepEqual(seen(), ['page POST /target']);
});

for (const delayed of [false, true]) {
  const phase = delayed ? 'during lookup' : 'after attachment';
  inChrome('a WASM restart aborts its existing registration at the 300 ms deadline ' + phase, async ({ run, open, cdp }, t) => {
    await grant(cdp);
    reportArrived = Promise.withResolvers();
    const first = await run('report(null)');
    assert.ok(first.active);
    await reportArrived.promise;
    await open(at.page + '/?deadline');
    const result = await run(`restartWithDeadline(${delayed})`);
    assert.equal(result.attached.delegated, !delayed);
    assert.equal(result.attached.state, delayed ? Failed : TransferStateCode.Running);
    assert.equal(result.done?.state, Failed, json(result));
    assert.equal(result.done.errorMessage, 'timeout');
    assert.ok(result.elapsed >= 290 && result.elapsed < 1500, json(result));
    t.diagnostic(`Timed out ${phase} after ${result.elapsed.toFixed(1)} ms`);
    assert.equal(await run('reportAborted'), first.active);
    assert.equal(await run('reportRegistered(' + json(first.active) + ')'), false);
    assert.deepEqual(seen(), ['page POST /held']);
  });
}

inChrome('two Chrome tabs racing different WASM uploads for the same ID send only one POST', async ({ run, cdp, newTab }) => {
  await grant(cdp);
  await run('openReports()');
  const peer = await newTab();
  await peer.open(at.page + '/?peer');
  await peer.run('openReports()');
  reportArrived = Promise.withResolvers();
  const starts = await Promise.all([run, peer.run].map((call, i) =>
    call(`startReport('race', { path: '/held?tab=${i}' })`)));
  const registered = await run('navigator.serviceWorker.ready.then(r => r.backgroundFetch.getIds())');
  assert.equal(registered.length, 1, json(starts));
  assert.deepEqual(starts.map((s) => s.delegated), [true, true]);
  assert.deepEqual(await run('reportUrls()'), await peer.run('reportUrls()'));
  await reportArrived.promise;
  assert.deepEqual(seen(), ['page POST /held']);
  await run("cancelReport('race')");
  assert.equal(await run('reportAborted'), registered[0]);
});

inChrome('both Chrome targets read a single POST response while one tab is busy', async ({ run, open, cdp, newTab }, t) => {
  await grant(cdp);
  const peer = await newTab();
  await peer.cdp.send('Runtime.addBinding', { name: 'reading' });
  const expected = [];
  for (let i = 0; i < 5; i++) {
    if (i) await open(at.page + '/?reader=' + i);
    await run('openReports()');
    const id = 'busy-' + i;
    reportArrived = Promise.withResolvers();
    retention = Promise.withResolvers();
    const start = await run(`startReport('${id}', { path: '/gate' })`);
    assert.equal(start.delegated, true, json(start));
    await peer.open(at.page + '/?peer=' + i);
    assert.deepEqual(await peer.run('restoreReports()'), [at.page + '/gate']);
    const response = await reportArrived.promise;
    const done = [run, peer.run].map((call) => call(`finishReport('${id}')`));
    const blocked = await blockReader(peer, response);
    const results = await Promise.all(done);
    const held = await retention.promise;
    t.diagnostic(`${id} blocked ${blocked.toFixed(1)} ms, worker held ${held.toFixed(1)} ms, states ${json(results)}`);
    assert.deepEqual(results, [complete(true, true), complete(true, true)]);
    expected.push(['POST', '/gate', id]);
    assert.deepEqual(hits.map((hit) => hit.slice(1, 4)), expected);
  }
}, { timeout: 180_000 });

inChrome('cancel during reload aborts v1 before a same-tick WASM restart sends v2', async ({ run, open, cdp }, t) => {
  await grant(cdp);
  await run('openReports()');
  const first = await run("startReport('replace', { payload: 'v1' })");
  assert.equal(first.delegated, true);
  const [original] = await run('navigator.serviceWorker.ready.then(r => r.backgroundFetch.getIds())');
  assert.ok(original);
  await open(at.page + '/?replace');
  const done = await run(`(async () => {
    await openReports(false);
    const restored = startReport('replace', { payload: 'v1' });
    cancelReport('replace');
    const next = startReport('replace', { payload: 'v2' });
    await Promise.all([restored, next]);
    return finishReport('replace');
  })()`);
  t.diagnostic('Restart outcome ' + json({ done, hits }));
  assert.deepEqual(hits.map((hit) => hit.slice(1, 4)), [['POST', '/target', 'v2']]);
  assert.deepEqual(done, complete(true, done.delegated));
  assert.equal(await run('reportAborted'), original);
});

inChrome('a cold worker releases the POST response promptly after Chrome restarts it', async ({ run, cdp }, t) => {
  await grant(cdp);
  await run('openReports()');
  reportArrived = Promise.withResolvers();
  retention = Promise.withResolvers();
  assert.equal((await run("startReport('cold', { path: '/gate' })")).delegated, true);
  const response = await reportArrived.promise;
  await cdp.send('ServiceWorker.enable');
  const stopped = cdp.waitForEvent('ServiceWorker.workerVersionUpdated',
    ({ versions }) => versions.some((v) => v.runningStatus === 'stopped' && v.status === 'activated'));
  await cdp.send('ServiceWorker.stopAllWorkers');
  await stopped.promise;
  response.end('ok');
  assert.deepEqual(await run("finishReport('cold')"), complete(true, true));
  const held = await retention.promise;
  t.diagnostic(`Cold worker held the response for ${held.toFixed(1)} ms`);
  assert.ok(held < 1500);
  assert.deepEqual(hits.map((hit) => hit.slice(1, 4)), [['POST', '/gate', 'cold']]);
});
