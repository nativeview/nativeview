// The module guide (`docs/*.mdx`) shows the regions of this file, so they compile and run here.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { createServer, type AddressInfo } from 'node:http';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as host from '@nativeview/host';
import { loadHttpWasm } from '../web.ts';

// #region quickstart
import { HttpMethod, type HttpClient, type HttpRequest } from '../index.ts';

/** A request with the default limits; `0` and `null` select them. */
const request = (url: string, options: Partial<HttpRequest> = {}): HttpRequest => ({
  method: HttpMethod.Get,
  url,
  headers: [],
  body: new Uint8Array(0),
  bodySource: null,
  followRedirects: true,
  timeoutMs: 0,
  connectTimeoutMs: 0,
  readTimeoutMs: 0,
  maxResponseBytes: 0,
  sessionId: 0n,
  customMethod: null,
  redirectPolicyOverride: null,
  cachePolicyOverride: null,
  webOptions: null,
  ...options,
});

async function loadProfile(http: HttpClient, url: string): Promise<string> {
  const response = await http.send(
    request(url, { headers: [{ name: 'Accept', value: 'application/json' }], timeoutMs: 5000 }),
  );
  return new TextDecoder().decode(response.body);
}
// #endregion quickstart

// #region read-stream
async function readLog(http: HttpClient, url: string, show: (part: Uint8Array) => void): Promise<void> {
  const listening = new AbortController();
  // Without credits only the response head arrives, so nothing is missed before the loops run.
  const stream = http.openStream(0n, request(url), 0);
  const read = async () => {
    for await (const part of http.streamChunk(listening.signal)) {
      if (part.streamId !== stream) continue;
      show(part.chunk);
      if (part.eof) return;
      http.grantReadCredits(stream, part.chunk.length);
    }
  };
  const watch = async () => {
    for await (const end of http.streamClosed(listening.signal)) {
      if (end.streamId !== stream) continue;
      if (end.status !== 0) throw new Error(`the log broke off (${end.status})`);
      return;
    }
  };
  const done = Promise.all([read(), watch()]);
  try {
    http.grantReadCredits(stream, 64 * 1024);
    await done;
  } finally {
    listening.abort();
    http.cancelStream(stream);
  }
}
// #endregion read-stream

// #region push-body
async function sendNotes(http: HttpClient, url: string, notes: string[]): Promise<void> {
  const stream = http.openStream(
    0n,
    request(url, { method: HttpMethod.Post, bodySource: { tag: 'Stream' } }),
    64 * 1024,
  );
  for (const note of notes) {
    // Resolves once there is room for more, so a slow connection slows the loop down.
    await http.writeStreamChunk(stream, note, false);
  }
  await http.writeStreamChunk(stream, '', true);
}
// #endregion push-body

// #region download
import { HttpConflictPolicy, HttpTransferState } from '../index.ts';

function startDownload(http: HttpClient, url: string, name: string): string {
  return http.startDownload(0n, {
    transferId: null,
    url,
    method: HttpMethod.Get,
    headers: [],
    destPath: name,
    conflictPolicy: HttpConflictPolicy.FailIfExists,
    expectedSha256: null,
    mode: { tag: 'Foreground' },
    constraints: null,
    timeoutMs: 0,
  });
}

/** Resolves once the transfer has completed and rejects if it fails. */
async function finished(http: HttpClient, id: string, signal: AbortSignal): Promise<void> {
  for await (const { event } of http.transferState(signal)) {
    if (event.transferId !== id) continue;
    if (event.state === HttpTransferState.Completed) return;
    if (event.state === HttpTransferState.Failed) throw new Error(event.errorMessage ?? 'failed');
  }
}

function resumeDownload(http: HttpClient, id: string, resumeToken: Uint8Array): string {
  return http.resumeTransfer(0n, {
    transferId: id,
    resumeToken,
    destPath: null,
    conflictPolicy: HttpConflictPolicy.FailIfExists,
    expectedSha256: null,
    headers: [],
    mode: { tag: 'Foreground' },
    constraints: null,
    timeoutMs: 0,
  });
}
// #endregion download

// #region session
import {
  HttpCachePolicy,
  HttpCookieMode,
  HttpEngine,
  HttpSchemePolicy,
  HttpSsrfPolicy,
  HttpTlsVersion,
  HttpTracePropagation,
  type HttpSessionConfig,
} from '../index.ts';

const accountSession: HttpSessionConfig = {
  engine: HttpEngine.Platform,
  ssrfPolicy: HttpSsrfPolicy.AllowAll,
  schemePolicy: HttpSchemePolicy.HttpAndHttps,
  tls: {
    minVersion: HttpTlsVersion.Tls12,
    maxVersion: HttpTlsVersion.Tls13,
    spkiSha256Pins: [],
    extraCaPem: [],
    clientIdentity: null,
  },
  proxy: { tag: 'System' },
  cache: {
    policy: HttpCachePolicy.UseProtocol,
    memoryCapacityBytes: 0n,
    diskCapacityBytes: 0n,
    diskPath: null,
  },
  // The cookies of the page, which are the only ones a page has.
  cookies: { mode: HttpCookieMode.SharedWithWebView, storagePath: null },
  constraints: {
    allowsCellular: true,
    allowsExpensive: true,
    allowsConstrained: true,
    waitsForConnectivity: false,
  },
  redirectPolicy: { tag: 'Follow', maxHops: 5 },
  defaultHeaders: [{ name: 'Accept-Language', value: 'en' }],
  userAgent: null,
  tracePropagation: HttpTracePropagation.Disabled,
  backgroundSessionId: null,
};

function signOut(http: HttpClient, session: bigint): void {
  // Cancels what is running in the session.
  http.closeSession(session);
}
// #endregion session

const wasmPath =
  process.env.NV_HTTP_WASM ||
  resolve(
    dirname(fileURLToPath(import.meta.url)),
    '../../../../../target/wasm32-unknown-unknown/debug/nativeview_http.wasm',
  );
const file = Uint8Array.from({ length: 200_000 }, (_, i) => i % 251);

test('the guide works on the WebAssembly module', { skip: !existsSync(wasmPath), timeout: 30_000 }, async () => {
  let notes = '';
  const server = createServer((req, res) => {
    const range = String(req.headers.range ?? '');
    if (req.url === '/profile') res.end(String(req.headers.accept));
    else if (req.url === '/log') res.end(file);
    else if (req.url === '/cut') {
      res.writeHead(200, { 'Content-Length': '10' });
      res.write('half', () => res.destroy());
    } else if (req.url === '/notes') {
      req.on('data', (part) => (notes += new TextDecoder().decode(part)));
      req.on('end', () => res.end());
    } else if (req.url === '/map' && range) {
      const start = Number(range.slice(6, -1));
      res.writeHead(206, {
        ETag: '"1"',
        'Content-Range': `bytes ${start}-${file.length - 1}/${file.length}`,
        'Content-Length': String(file.length - start),
      });
      res.end(file.subarray(start));
    } else if (req.url === '/map') {
      res.writeHead(200, { ETag: '"1"', 'Accept-Ranges': 'bytes', 'Content-Length': String(file.length) });
      res.write(file.subarray(0, file.length / 2));
    } else res.end(String(req.headers['accept-language']));
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const loaded = await loadHttpWasm(readFileSync(wasmPath), new host.WasmServiceRouter());
  const http = loaded.client;
  try {
    assert.equal(await loadProfile(http, `${base}/profile`), 'application/json');

    const log: number[] = [];
    await readLog(http, `${base}/log`, (part) => log.push(...part));
    assert.deepEqual(Uint8Array.from(log), file);
    await assert.rejects(() => readLog(http, `${base}/cut`, () => {}), Error);
    assert.throws(
      () => http.grantReadCredits(1n << 40n, 1),
      (e: unknown) => e instanceof host.DirectError && e.code === host.ModStatus.NotFound,
    );

    await sendNotes(http, `${base}/notes`, ['one ', 'two ', 'three']);
    while (notes !== 'one two three') await new Promise((next) => setTimeout(next, 5));

    const listening = new AbortController();
    const id = startDownload(http, `${base}/map`, 'map.bin');
    for await (const { progress } of http.transferProgress(listening.signal)) {
      if (progress.transferId === id && progress.bytesTransferred > 0n) break;
    }
    const token = await http.pauseTransfer(id);
    assert.ok(token);
    const done = finished(http, id, listening.signal);
    assert.equal(resumeDownload(http, id, token), id);
    await done;
    listening.abort();
    assert.deepEqual(loaded.transfers.getDownloadedBytes(id), file);

    // What only the browser decides cannot be asked for.
    const refused: Partial<HttpSessionConfig>[] = [
      { ssrfPolicy: HttpSsrfPolicy.AllowLoopback },
      { proxy: { tag: 'Direct' } },
      { cookies: { mode: HttpCookieMode.Ephemeral, storagePath: null } },
      { userAgent: 'App/1' },
      { tls: { ...accountSession.tls, maxVersion: HttpTlsVersion.Tls12 } },
      { proxy: { tag: 'Manual', url: 'http://proxy.test', username: null, password: null, bypassHosts: [] } },
      { constraints: { ...accountSession.constraints, allowsCellular: false } },
      { tls: { ...accountSession.tls, minVersion: HttpTlsVersion.Tls13 } },
      { tls: { ...accountSession.tls, spkiSha256Pins: [{ host: 'a.test', spkiSha256Pins: [new Uint8Array(32)], includeSubdomains: false }] } },
    ];
    for (const setting of refused) {
      assert.throws(
        () => http.createSession({ ...accountSession, ...setting }),
        (e: unknown) => e instanceof host.DirectError && e.code === host.ModStatus.Unsupported,
      );
    }

    const httpsOnly = http.createSession({ ...accountSession, schemePolicy: HttpSchemePolicy.HttpsOnly });
    await assert.rejects(() => http.sendWithSession(httpsOnly, request(`${base}/me`)), host.DirectError);

    const session = http.createSession(accountSession);
    const seen = await http.sendWithSession(session, request(`${base}/me`));
    assert.equal(new TextDecoder().decode(seen.body), 'en');
    signOut(http, session);
    await assert.rejects(() => http.sendWithSession(session, request(`${base}/me`)));
  } finally {
    loaded.dispose();
    server.closeAllConnections?.();
    server.close();
  }
});

test('calls through the shared router behave like calls to the module', { skip: !existsSync(wasmPath), timeout: 30_000 }, async () => {
  const seen: Array<string | undefined> = [];
  const server = createServer((req, res) => {
    const range = String(req.headers.range ?? '');
    seen.push(String(req.headers.traceparent ?? ''), String(req.headers['x-app'] ?? ''), range);
    if (req.url === '/slow') return;
    if (range) {
      const start = Number(range.slice(6, -1));
      res.writeHead(206, { ETag: '"1"', 'Content-Range': `bytes ${start}-${file.length - 1}/${file.length}` });
      res.end(file.subarray(start));
    } else {
      res.writeHead(200, { ETag: '"1"', 'Content-Length': String(file.length) });
      res.write(file.subarray(0, 1000));
    }
  });
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const router = new host.WasmServiceRouter();
  const loaded = await loadHttpWasm(readFileSync(wasmPath), router);
  const { HttpClient: Client } = await import('../index.ts');
  const http = Client.fromTransport(router);
  const status = (code: number) => (e: unknown) => e instanceof host.DirectError && e.code === code;
  const { Cancelled, InvalidArg, NotFound, PermissionDenied, Unsupported } = host.ModStatus;
  try {
    const session = http.createSession({
      ...accountSession,
      defaultHeaders: [{ name: 'X-App', value: 'yes' }],
      tracePropagation: HttpTracePropagation.W3cTraceContext,
      backgroundSessionId: 'app/üñ',
    });
    const download = {
      transferId: 'dl-é',
      url: `${base}/map`,
      method: HttpMethod.Get,
      headers: [],
      destPath: 'map',
      conflictPolicy: HttpConflictPolicy.Overwrite,
      expectedSha256: null,
      mode: { tag: 'Foreground' as const },
      constraints: null,
      timeoutMs: 0,
    };
    const list = () => http.listTransfers(session)[0];
    assert.equal(http.startDownload(session, download), 'dl-é');
    while ((list()?.bytesTransferred ?? 0n) === 0n) await new Promise((next) => setTimeout(next, 2));
    assert.throws(() => http.startDownload(session, download), status(InvalidArg));
    const token = await http.pauseTransfer('dl-é');
    assert.ok(token);

    const resume = { ...download, resumeToken: token };
    const httpsOnly = http.createSession({ ...accountSession, schemePolicy: HttpSchemePolicy.HttpsOnly });
    assert.throws(() => http.resumeTransfer(httpsOnly, resume), status(PermissionDenied));
    assert.equal(http.resumeTransfer(session, resume), 'dl-é');
    await loaded.transfers.waitForTransfer('dl-é');
    assert.equal(list()?.state, HttpTransferState.Completed);
    assert.deepEqual(loaded.transfers.getDownloadedBytes('dl-é'), file);
    const [trace, app, , resumedTrace, resumedApp, range] = seen;
    assert.match(trace ?? '', /^00-[0-9a-f]{32}-[0-9a-f]{16}-01$/);
    assert.match(resumedTrace ?? '', /^00-/);
    assert.notEqual(trace, resumedTrace);
    assert.deepEqual([app, resumedApp, range], ['yes', 'yes', 'bytes=1000-']);

    http.ackBackgroundSession('app/üñ');
    assert.deepEqual(http.listTransfers(session), []);
    assert.throws(() => http.ackBackgroundSession('other'), status(NotFound));
    assert.throws(() => http.cancelTransfer('other'), status(NotFound));

    const upload = http.startUpload(session, {
      ...download,
      transferId: null,
      url: `${base}/slow`,
      method: HttpMethod.Post,
      body: { tag: 'Bytes', value: new Uint8Array(1) },
    });
    await assert.rejects(() => http.pauseTransfer(upload), status(Unsupported));
    http.cancelTransfer(upload);

    // What only the operating system could observe is refused, not dropped.
    const background = { discretionary: false, earliestBeginUnixMs: null, requiresUnmetered: false, requiresCharging: false, notificationTitle: null };
    const { constraints } = accountSession;
    for (const change of [
      { constraints: { ...constraints, allowsCellular: false } },
      { mode: { tag: 'Background' as const, value: { ...background, requiresUnmetered: true } } },
      { mode: { tag: 'Background' as const, value: { ...background, requiresCharging: true } } },
      { mode: { tag: 'Background' as const, value: { ...background, earliestBeginUnixMs: 1n } } },
    ]) {
      assert.throws(() => http.startDownload(session, { ...download, transferId: null, ...change }), status(Unsupported));
    }
    const inBackground = { ...download, transferId: null, mode: { tag: 'Background' as const, value: background } };
    assert.throws(() => http.startDownload(0n, inBackground), status(Unsupported), 'needs a background session');
    await assert.rejects(() => http.send(request(base, { connectTimeoutMs: 1 })), status(Unsupported));

    // IDs of sessions and refused streams are no streams.
    assert.throws(() => http.openStream(0n, request(base, { method: HttpMethod.Get, bodySource: { tag: 'Stream' } }), 1), status(InvalidArg));
    for (const id of [session, 1n, 2n]) assert.throws(() => http.grantReadCredits(id, 1), status(NotFound));

    const pending = assert.rejects(() => http.sendWithSession(session, request(`${base}/slow`)), status(Cancelled));
    http.closeSession(session);
    await pending;
  } finally {
    loaded.dispose();
    server.closeAllConnections?.();
    server.close();
  }
});

import { WebCredentialsMode, WebFetchMode, WebFetchPriority } from '../index.ts';

for (const kind of ['buffered request', 'stream', 'beacon']) {
  test(`W3C tracing omits automatic headers for a no-cors ${kind}`, { skip: !existsSync(wasmPath) }, async () => {
    const calls: Headers[] = [];
    const loaded = await loadHttpWasm(readFileSync(wasmPath), null, async (_url, init) => {
      calls.push(new Headers(init?.headers));
      return new Response('ok');
    });
    const http = loaded.client;
    const url = 'https://a.test/profile';
    const req = request(url, {
      method: HttpMethod.Post,
      webOptions: {
        credentials: WebCredentialsMode.SameOrigin, mode: WebFetchMode.NoCors,
        priority: WebFetchPriority.Auto, referrerPolicy: null, integrity: null, keepalive: false,
      },
    });
    const listening = new AbortController();
    try {
      const session = http.createSession({ ...accountSession, tracePropagation: HttpTracePropagation.W3cTraceContext });
      if (kind === 'beacon') assert.equal(http.sendBeacon(session, req), true);
      else if (kind === 'stream') {
        const closed = http.streamClosed(listening.signal)[Symbol.asyncIterator]().next();
        const streamId = http.openStream(session, req, 1024);
        const end = (await closed).value;
        assert.deepEqual([end.streamId, end.status], [streamId, 0]);
      } else assert.equal((await http.sendWithSession(session, req)).status, 200);
      assert.equal(calls.length, 1);
      assert.equal(calls[0]?.get('accept-language'), 'en');
      assert.equal(calls[0]?.has('traceparent'), false);
    } finally {
      listening.abort();
      loaded.dispose();
    }
  });
}

test('WASM fetch uses session scheme and redirect settings with request overrides', { skip: !existsSync(wasmPath) }, async () => {
  const calls: string[] = [];
  const loaded = await loadHttpWasm(readFileSync(wasmPath), null, async (url, init) => {
    calls.push(String(url));
    assert.equal(init?.redirect, 'manual');
    if (String(url).endsWith('/done')) return new Response('ok');
    return new Response(null, {
      status: 307, headers: { Location: String(url).endsWith('/down') ? 'http://b.test/' : '/done' },
    });
  });
  const http = loaded.client;
  try {
    const strict = http.createSession({ ...accountSession, schemePolicy: HttpSchemePolicy.HttpsOnly });
    const manual = http.createSession({ ...accountSession, redirectPolicy: { tag: 'Manual' } });
    const limited = http.createSession({ ...accountSession, redirectPolicy: { tag: 'Follow', maxHops: 0 } });
    const url = 'https://a.test/start';
    await assert.rejects(() => http.sendWithSession(strict, request('https://a.test/down')),
      (e: unknown) => e instanceof host.DirectError && e.code === host.ModStatus.PermissionDenied);
    assert.deepEqual(calls, ['https://a.test/down']);
    assert.equal((await http.sendWithSession(strict, request(url, { followRedirects: false }))).status, 307);
    assert.equal((await http.sendWithSession(manual, request(url))).status, 307);
    assert.equal((await http.sendWithSession(manual, request(url, {
      followRedirects: false, redirectPolicyOverride: { tag: 'Follow', maxHops: 1 },
    }))).finalUrl, 'https://a.test/done');
    await assert.rejects(() => http.sendWithSession(limited, request(url)),
      (e: unknown) => e instanceof host.DirectError && e.code === host.ModStatus.IoError);
    assert.equal(calls.length, 6);
  } finally {
    loaded.dispose();
  }
});

test('a WASM session with the default redirect policy leaves redirects and beacons to the browser', { skip: !existsSync(wasmPath) }, async () => {
  const modes: Array<RequestRedirect | undefined> = [];
  const beacons: string[] = [];
  const loaded = await loadHttpWasm(readFileSync(wasmPath), null, async (_url, init) => {
    modes.push(init?.redirect);
    return new Response('ok');
  }, { preferNavigatorBeacon: true, beaconImpl: (url) => { beacons.push(url); return true; } });
  const http = loaded.client;
  const url = 'https://a.test/start';
  const sent = async (session: bigint, options: Partial<HttpRequest> = {}) => {
    modes.length = 0;
    await http.sendWithSession(session, request(url, options));
    return modes[0];
  };
  try {
    const session = { ...accountSession, defaultHeaders: [] };
    const open = http.createSession(session);
    assert.equal(await sent(0n), 'follow');
    assert.equal(await sent(open), 'follow');
    // A limit given with the request is the caller's own, even when it equals the default.
    assert.equal(await sent(open, { redirectPolicyOverride: { tag: 'Follow', maxHops: 5 } }), 'manual');
    const limited = http.createSession({ ...session, redirectPolicy: { tag: 'Follow', maxHops: 4 } });
    assert.equal(await sent(limited), 'manual');
    const strict = http.createSession({ ...session, schemePolicy: HttpSchemePolicy.HttpsOnly });
    assert.equal(await sent(strict), 'manual');

    const ping = (options: Partial<HttpRequest> = {}) =>
      request(url, { method: HttpMethod.Post, body: new Uint8Array([1]), ...options });
    modes.length = 0;
    // The session has a cache policy, which means nothing for an answer that nobody reads.
    for (const id of [0n, open]) assert.equal(http.sendBeacon(id, ping()), true);
    assert.deepEqual([beacons, modes], [[url, url], []]);
    // `navigator.sendBeacon` cannot keep to any of these.
    const tagged = http.createSession(accountSession);
    for (const [id, options] of [
      [limited, {}], [strict, {}], [tagged, {}],
      [open, { followRedirects: false }], [open, { cachePolicyOverride: HttpCachePolicy.NoStore }],
    ] as const) {
      assert.equal(http.sendBeacon(id, ping(options)), true);
    }
    assert.deepEqual([beacons.length, modes], [2, ['manual', 'manual', 'follow', 'manual', 'follow']]);
  } finally {
    loaded.dispose();
  }
});
