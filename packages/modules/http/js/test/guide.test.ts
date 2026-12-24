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
  cookies: { mode: HttpCookieMode.Ephemeral, storagePath: null },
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
