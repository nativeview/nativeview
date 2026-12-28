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

test('openStream streamChunk eliminates 3x WASM round-trip copies (single wire-frame copy + zero slice copies)', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_HTTP_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_http.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath}); run cargo xtask module build http --target wasm32-unknown-unknown`);
    return;
  }

  const CHUNKS = 16;
  const CHUNK_BYTES = 4096;
  const makeMockFetch = (): typeof fetch =>
    (async (url: string | URL | Request) => {
      let idx = 0;
      const stream = new ReadableStream<Uint8Array>({
        pull(ctrl) {
          if (idx < CHUNKS) {
            const c = new Uint8Array(CHUNK_BYTES);
            c.fill((idx + 1) & 0xff);
            idx += 1;
            ctrl.enqueue(c);
          } else {
            ctrl.close();
          }
        },
      });
      return new Response(stream, { status: 200, headers: { 'x-url': String(url) } });
    }) as typeof fetch;

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadHttpWasm(readFileSync(wasmPath), router, makeMockFetch());
  try {
    const client = loaded.client;
    const ac = new AbortController();

    const origSet = Uint8Array.prototype.set;
    const origSlice = Uint8Array.prototype.slice;
    let setCalls = 0;
    let setBytes = 0;
    let sliceCalls = 0;
    let counting = false;

    Uint8Array.prototype.set = function (this: Uint8Array, array: ArrayLike<number>, offset?: number): void {
      if (counting && array.length >= CHUNK_BYTES) {
        setCalls += 1;
        setBytes += array.length;
      }
      return origSet.call(this, array, offset);
    };
    Uint8Array.prototype.slice = function (this: Uint8Array, start?: number, end?: number): Uint8Array<ArrayBuffer> {
      if (counting && this.byteLength >= CHUNK_BYTES) {
        sliceCalls += 1;
      }
      return origSlice.call(this, start, end);
    };

    try {
      const received: Uint8Array[] = [];
      let streamId = 0n;
      const chunkDone = (async () => {
        for await (const ev of client.streamChunk(ac.signal)) {
          if (ev.streamId !== streamId) continue;
          if (ev.eof) break;
          received.push(ev.chunk);
          client.grantReadCredits(streamId, CHUNK_BYTES);
        }
      })();
      const closedDone = (async () => {
        for await (const ev of client.streamClosed(ac.signal)) {
          if (ev.streamId === streamId) break;
        }
      })();

      counting = true;
      streamId = client.openStream(
        0n,
        makeReq({
          method: HttpMethod.Get,
          url: 'https://example.com/zero-copy-stream',
          headers: [],
          body: new Uint8Array(0),
          timeoutMs: 5_000,
          maxResponseBytes: CHUNKS * CHUNK_BYTES,
          followRedirects: true,
        }),
        CHUNK_BYTES,
      );
      await Promise.all([chunkDone, closedDone]);
      counting = false;
      ac.abort();

      assert.equal(received.length, CHUNKS);
      for (let i = 0; i < CHUNKS; i += 1) {
        const expected = (i + 1) & 0xff;
        assert.equal(received[i]!.byteLength, CHUNK_BYTES);
        assert.equal(received[i]![0], expected);
        assert.equal(received[i]![CHUNK_BYTES - 1], expected);
      }
      // Exactly 1 copy per chunk into the event wire frame (down from 3x WASM round-trip copies)
      // and 0 Uint8Array.slice copies out of WASM linear memory.
      assert.equal(setCalls, CHUNKS, `expected 1 copy per chunk (${CHUNKS}), got ${setCalls}`);
      assert.equal(setBytes, CHUNKS * CHUNK_BYTES);
      assert.equal(sliceCalls, 0, `expected 0 WASM linear-memory slice copies, got ${sliceCalls}`);

      // Without any active event subscriber, streaming emits perform 0 copies.
      setCalls = 0;
      sliceCalls = 0;
      counting = true;
      const silentId = client.openStream(
        0n,
        makeReq({
          method: HttpMethod.Get,
          url: 'https://example.com/silent-stream',
          headers: [],
          body: new Uint8Array(0),
          timeoutMs: 5_000,
          maxResponseBytes: CHUNKS * CHUNK_BYTES,
          followRedirects: true,
        }),
        CHUNKS * CHUNK_BYTES,
      );
      await new Promise((r) => setTimeout(r, 30));
      counting = false;
      client.cancelStream(silentId);
      assert.equal(setCalls, 0, 'unsubscribed stream must perform 0 chunk copies');
      assert.equal(sliceCalls, 0, 'unsubscribed stream must perform 0 slice copies');

      // Multi-chunk buffered send() writes each ReadableStream chunk directly into WASM linear
      // memory (1 copy per chunk; zero JS concat copy and zero WireWriter body copy).
      setCalls = 0;
      setBytes = 0;
      counting = true;
      const bufferedResp = await client.send({
        url: 'https://example.com/multi-chunk-send',
        maxResponseBytes: CHUNKS * CHUNK_BYTES,
      });
      counting = false;
      assert.equal(bufferedResp.status, 200);
      assert.equal(bufferedResp.body.byteLength, CHUNKS * CHUNK_BYTES);
      for (let i = 0; i < CHUNKS; i += 1) {
        const expected = (i + 1) & 0xff;
        assert.equal(bufferedResp.body[i * CHUNK_BYTES], expected);
        assert.equal(bufferedResp.body[(i + 1) * CHUNK_BYTES - 1], expected);
      }
      assert.equal(setCalls, CHUNKS, `expected 1 direct WASM copy per chunk (${CHUNKS}), got ${setCalls}`);
      assert.equal(setBytes, CHUNKS * CHUNK_BYTES);
    } finally {
      Uint8Array.prototype.set = origSet;
      Uint8Array.prototype.slice = origSlice;
    }
  } finally {
    loaded.dispose();
  }
});

test('openStream slices chunks exceeding WIRE_DEFAULT_MAX_BYTES (>16 MiB) into valid wire frames', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_HTTP_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_http.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath}); run cargo xtask module build http --target wasm32-unknown-unknown`);
    return;
  }

  const MAX = _nv.WIRE_DEFAULT_MAX_BYTES;
  const TAIL = 4096;
  const TOTAL = MAX + TAIL;
  const bigChunk = new Uint8Array(TOTAL);
  bigChunk[0] = 0x11;
  bigChunk[MAX - 1] = 0x22;
  bigChunk[MAX] = 0x33;
  bigChunk[TOTAL - 1] = 0x44;

  const mockFetch = (async (url: string | URL | Request) => {
    let sent = false;
    const stream = new ReadableStream<Uint8Array>({
      pull(ctrl) {
        if (!sent) {
          sent = true;
          ctrl.enqueue(bigChunk);
        } else {
          ctrl.close();
        }
      },
    });
    return new Response(stream, { status: 200, headers: { 'x-url': String(url) } });
  }) as typeof fetch;

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadHttpWasm(readFileSync(wasmPath), router, mockFetch);
  try {
    const client = loaded.client;
    const ac = new AbortController();
    const frames: Array<{ len: number; first: number | undefined; last: number | undefined; eof: boolean }> = [];
    let streamId = 0n;
    const chunkDone = (async () => {
      for await (const ev of client.streamChunk(ac.signal)) {
        if (ev.streamId !== streamId) continue;
        frames.push({
          len: ev.chunk.byteLength,
          first: ev.chunk[0],
          last: ev.chunk[ev.chunk.byteLength - 1],
          eof: ev.eof,
        });
        if (ev.eof) break;
      }
    })();
    const closedDone = (async () => {
      for await (const ev of client.streamClosed(ac.signal)) {
        if (ev.streamId === streamId) break;
      }
    })();

    streamId = client.openStream(
      0n,
      makeReq({
        method: HttpMethod.Get,
        url: 'https://example.com/oversized-chunk',
        headers: [],
        body: new Uint8Array(0),
        timeoutMs: 5_000,
        maxResponseBytes: 0,
        followRedirects: true,
      }),
      TOTAL,
    );
    await Promise.all([chunkDone, closedDone]);
    ac.abort();

    assert.deepEqual(frames, [
      { len: MAX, first: 0x11, last: 0x22, eof: false },
      { len: TAIL, first: 0x33, last: 0x44, eof: false },
      { len: 0, first: undefined, last: undefined, eof: true },
    ]);
  } finally {
    loaded.dispose();
  }
});

test('start_fetch completes pending WASM request cleanly if host.claim throws during fulfillment', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_HTTP_WASM ||
    resolve(here, '../../../../../target/wasm32-unknown-unknown/debug/nativeview_http.wasm');
  if (!existsSync(wasmPath)) {
    t.skip(`WASM module not built (${wasmPath})`);
    return;
  }

  const mockFetch = (async (url: string | URL | Request) =>
    new Response(new Uint8Array([1, 2, 3, 4]), { status: 200, headers: { 'x-url': String(url) } })) as typeof fetch;

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadHttpWasm(readFileSync(wasmPath), router, mockFetch);
  try {
    const origClaim = loaded.host.claim.bind(loaded.host);
    let failNextLargeClaim = false;
    loaded.host.claim = (len: number) => {
      if (failNextLargeClaim) {
        failNextLargeClaim = false;
        throw new Error('simulated WASM OOM during response write');
      }
      return origClaim(len);
    };

    const req = makeReq({
      method: HttpMethod.Get,
      url: 'https://example.com/oom',
      headers: [],
      body: new Uint8Array(0),
      timeoutMs: 5_000,
      maxResponseBytes: 65_536,
      followRedirects: true,
    });
    // Request encoding calls claim() synchronously; arm the OOM fault right after dispatch
    // so it fires inside the async fulfillment handler when writing the response into WASM.
    const pending = loaded.client.send(req);
    failNextLargeClaim = true;
    await assert.rejects(
      () => pending,
      (e: unknown) => e instanceof _nv.DirectError && e.code !== _nv.ModStatus.Ok,
    );

    // Subsequent request succeeds cleanly (no leaked asyncSinks / stuck state).
    const ok = await loaded.client.send(req);
    assert.equal(ok.status, 200);
    assert.deepEqual(Array.from(ok.body), [1, 2, 3, 4]);
  } finally {
    loaded.dispose();
  }
});
