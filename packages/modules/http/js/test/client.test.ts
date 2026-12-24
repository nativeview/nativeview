import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { createServer, type AddressInfo } from 'node:http';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  HttpClient,
  HttpMethod,
  HttpMethods,
  HttpProtocol,
  decodeHttpRequestWire,
  encodeHttpResponseWire,
  loadHttpWasm,
  type HttpHeader,
  type HttpRequest,
  type HttpResponse,
} from '../index.ts';

function makeReq(partial: Pick<HttpRequest, 'method' | 'url' | 'headers' | 'body' | 'timeoutMs' | 'maxResponseBytes' | 'followRedirects'>): HttpRequest {
  return {
    ...partial,
    sessionId: 0n,
    customMethod: null,
    bodySource: null,
    connectTimeoutMs: 0,
    readTimeoutMs: 0,
    redirectPolicyOverride: null,
    cachePolicyOverride: null,
    webOptions: null,
  };
}

const METHOD_NAMES: Record<number, string> = {
  [HttpMethod.Get]: 'GET',
  [HttpMethod.Post]: 'POST',
  [HttpMethod.Put]: 'PUT',
  [HttpMethod.Patch]: 'PATCH',
  [HttpMethod.Delete]: 'DELETE',
  [HttpMethod.Head]: 'HEAD',
  [HttpMethod.Options]: 'OPTIONS',
};

async function startLocalServer(): Promise<{ baseUrl: string; close: () => Promise<void> }> {
  const server = createServer((req, res) => {
    const chunks: Uint8Array[] = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      const url = req.url ?? '/';
      if (url === '/hello') {
        res.writeHead(200, {
          'Content-Type': 'text/plain; charset=utf-8',
          'X-Test-Server': 'node-loopback',
        });
        res.end('hello-from-node-http-server');
      } else if (url === '/echo' && req.method === 'POST') {
        let total = 0;
        for (const c of chunks) total += c.byteLength;
        const body = new Uint8Array(total);
        let off = 0;
        for (const c of chunks) {
          body.set(c, off);
          off += c.byteLength;
        }
        const text = _nv.decodeUtf8Strict(body);
        res.writeHead(200, { 'Content-Type': 'text/plain' });
        res.end(`echo:${text}`);
      } else if (url === '/slow') {
        // Deliberately held open until caller aborts.
        setTimeout(() => {
          res.writeHead(200, { 'Content-Type': 'text/plain' });
          res.end('slow');
        }, 5_000);
      } else {
        res.writeHead(404, { 'Content-Type': 'text/plain' });
        res.end('missing');
      }
    });
  });
  await new Promise<void>((resolveListen) => server.listen(0, '127.0.0.1', resolveListen));
  const addr = server.address() as AddressInfo;
  return {
    baseUrl: `http://127.0.0.1:${addr.port}`,
    close: () => new Promise<void>((r) => server.close(() => r())),
  };
}

class FetchHttpTransport implements NvServiceTransport {
  calls = 0;

  invokeSync(_serviceId: number, _methodId: number, _request: Uint8Array): Uint8Array {
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'HTTP is async');
  }

  async invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: { signal?: AbortSignal },
  ): Promise<Uint8Array> {
    if (serviceId !== HttpClient.SERVICE_ID || methodId !== HttpMethods.send) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
    this.calls += 1;
    const r = new _nv.WireReader(request);
    const req = decodeHttpRequestWire(r);
    r.requireEnd();
    const res = await fetch(req.url, {
      method: METHOD_NAMES[req.method] ?? 'GET',
      headers: req.headers.map((h) => [h.name, h.value] as [string, string]),
      body: req.method === HttpMethod.Get || req.method === HttpMethod.Head || req.body.length === 0 ? undefined : req.body.slice(),
      signal: options?.signal,
    });
    const respHeaders: HttpHeader[] = [];
    res.headers.forEach((value, name) => respHeaders.push({ name, value }));
    const body = new Uint8Array(await res.arrayBuffer());
    const out: HttpResponse = {
      status: res.status,
      headers: respHeaders,
      body,
      finalUrl: res.url || req.url,
      protocol: HttpProtocol.Unknown,
      metrics: null,
    };
    const w = new _nv.WireWriter();
    encodeHttpResponseWire(w, out);
    return w.toBytes();
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

test('HttpClient.fromTransport executes live GET/POST/404 against local HTTP server', async () => {
  const srv = await startLocalServer();
  try {
    const tx = new FetchHttpTransport();
    const client = HttpClient.fromTransport(tx);

    const getResp = await client.send(makeReq({
      method: HttpMethod.Get,
      url: `${srv.baseUrl}/hello`,
      headers: [{ name: 'X-Caller', value: 'ts-transport' }],
      body: new Uint8Array(0),
      timeoutMs: 5_000,
      maxResponseBytes: 65_536,
      followRedirects: true,
    }));
    assert.equal(getResp.status, 200);
    assert.equal(_nv.decodeUtf8Strict(getResp.body), 'hello-from-node-http-server');
    assert.ok(
      getResp.headers.some((h) => h.name.toLowerCase() === 'x-test-server' && h.value === 'node-loopback'),
    );

    const postResp = await client.send(makeReq({
      method: HttpMethod.Post,
      url: `${srv.baseUrl}/echo`,
      headers: [{ name: 'Content-Type', value: 'text/plain' }],
      body: _nv.encodeUtf8Strict('ts-transport-body'),
      timeoutMs: 5_000,
      maxResponseBytes: 65_536,
      followRedirects: false,
    }));
    assert.equal(postResp.status, 200);
    assert.equal(_nv.decodeUtf8Strict(postResp.body), 'echo:ts-transport-body');
    assert.equal(tx.calls, 2);
  } finally {
    await srv.close();
  }
});

test('HttpClient.fromWasm + WasmServiceRouter execute live Rust wasm32 HttpHybrid + fetch() + AbortSignal against local server', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_HTTP_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_http.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath}); run cargo xtask module build http --target wasm32-unknown-unknown`);
    return;
  }

  const srv = await startLocalServer();
  try {
    const router = new _nv.WasmServiceRouter();
    const loaded = await loadHttpWasm(readFileSync(wasmPath), router);
    const client = loaded.client;
    const routedClient = HttpClient.fromTransport(router);

    try {
      // 1. Live GET via direct WASM client
      const getResp = await client.send(makeReq({
        method: HttpMethod.Get,
        url: `${srv.baseUrl}/hello`,
        headers: [{ name: 'X-Caller', value: 'ts-wasm' }],
        body: new Uint8Array(0),
        timeoutMs: 5_000,
        maxResponseBytes: 65_536,
        followRedirects: true,
      }));
      assert.equal(getResp.status, 200);
      assert.equal(_nv.decodeUtf8Strict(getResp.body), 'hello-from-node-http-server');

      // 2. Live POST via shared WasmServiceRouter (`HttpClient.fromTransport(router)`)
      const postResp = await routedClient.send(makeReq({
        method: HttpMethod.Post,
        url: `${srv.baseUrl}/echo`,
        headers: [{ name: 'Content-Type', value: 'text/plain' }],
        body: _nv.encodeUtf8Strict('wasm-http-body'),
        timeoutMs: 5_000,
        maxResponseBytes: 65_536,
        followRedirects: false,
      }));
      assert.equal(postResp.status, 200);
      assert.equal(_nv.decodeUtf8Strict(postResp.body), 'echo:wasm-http-body');

      // 3. Invalid URL rejected in Rust `nativeview_http::parse_url`
      await assert.rejects(
        () =>
          client.send(makeReq({
            method: HttpMethod.Get,
            url: 'not-a-valid-url',
            headers: [],
            body: new Uint8Array(0),
            timeoutMs: 5_000,
            maxResponseBytes: 65_536,
            followRedirects: false,
          })),
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
      );

      // 4. AbortSignal cancels in-flight fetch via `nv_mod_http_send_cancel`
      const ac = new AbortController();
      const pending = routedClient.send(
        makeReq({
          method: HttpMethod.Get,
          url: `${srv.baseUrl}/slow`,
          headers: [],
          body: new Uint8Array(0),
          timeoutMs: 10_000,
          maxResponseBytes: 65_536,
          followRedirects: false,
        }),
        { signal: ac.signal },
      );
      setTimeout(() => ac.abort(), 30);
      await assert.rejects(
        () => pending,
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.Cancelled,
      );

      // 5. v2 Capabilities + credit-gated openStream + sendBeacon through WASM & WasmServiceRouter
      const caps = routedClient.capabilities();
      assert.equal(caps.streamingResponse, true);
      assert.equal(caps.pauseResume, true);
      assert.equal(caps.transactionMetrics, true);
      assert.equal(caps.keepaliveBeacon, true);
      assert.equal(caps.hardenedSsrf, false);

      const streamAc = new AbortController();
      let streamId = 0n;
      let streamStatus = 0;
      const chunks: string[] = [];
      let closedStatus = -1;
      const headDone = (async () => {
        for await (const ev of routedClient.responseHead(streamAc.signal)) {
          if (ev.streamId === streamId) {
            streamStatus = ev.head.status;
            break;
          }
        }
      })();
      const chunkDone = (async () => {
        for await (const ev of routedClient.streamChunk(streamAc.signal)) {
          if (ev.streamId !== streamId) continue;
          assert.ok(ev.chunk.byteLength <= 8, `credit window violated: ${ev.chunk.byteLength} > 8`);
          chunks.push(_nv.decodeUtf8Strict(ev.chunk));
          if (!ev.eof) routedClient.grantReadCredits(streamId, 8);
          else break;
        }
      })();
      const closedDone = (async () => {
        for await (const ev of routedClient.streamClosed(streamAc.signal)) {
          if (ev.streamId === streamId) {
            closedStatus = ev.status;
            break;
          }
        }
      })();
      streamId = routedClient.openStream(
        0n,
        makeReq({
          method: HttpMethod.Get,
          url: `${srv.baseUrl}/hello`,
          headers: [],
          body: new Uint8Array(0),
          timeoutMs: 5_000,
          maxResponseBytes: 65_536,
          followRedirects: true,
        }),
        8,
      );
      await Promise.all([headDone, chunkDone, closedDone]);
      streamAc.abort();
      assert.equal(streamStatus, 200);
      assert.equal(chunks.join(''), 'hello-from-node-http-server');
      assert.equal(closedStatus, _nv.ModStatus.Ok);

      const beaconOk = routedClient.sendBeacon(
        0n,
        makeReq({
          method: HttpMethod.Post,
          url: `${srv.baseUrl}/echo`,
          headers: [],
          body: _nv.encodeUtf8Strict('beacon-ping'),
          timeoutMs: 0,
          maxResponseBytes: 0,
          followRedirects: false,
        }),
      );
      assert.equal(beaconOk, true);
      assert.throws(
        () =>
          routedClient.sendBeacon(
            0n,
            makeReq({
              method: HttpMethod.Post,
              url: `${srv.baseUrl}/echo`,
              headers: [],
              body: new Uint8Array(70_000),
              timeoutMs: 0,
              maxResponseBytes: 0,
              followRedirects: false,
            }),
          ),
        (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
      );
    } finally {
      loaded.dispose();
    }
  } finally {
    await srv.close();
  }
});
