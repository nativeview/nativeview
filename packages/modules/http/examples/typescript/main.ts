import { createServer, type IncomingMessage, type ServerResponse } from 'node:http';
import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  HttpClient,
  HttpMethod,
  HttpProtocol,
  decodeHttpRequestWire,
  encodeHttpResponseWire,
  type HttpHeader,
} from '../../js/index.ts';

/**
 * Wire `NvServiceTransport` backed by standard `fetch()` for standalone Node/web execution.
 * In WASM apps, construct `HttpClient.fromWasm(exports, host)`.
 */
class FetchHttpTransport implements NvServiceTransport {
  invokeSync(): Uint8Array {
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'Http.send is async');
  }

  async invokeAsync(_serviceId: number, _methodId: number, request: Uint8Array): Promise<Uint8Array> {
    const r = new _nv.WireReader(request);
    const req = decodeHttpRequestWire(r);
    r.requireEnd();
    const res = await fetch(req.url, {
      method: 'GET',
      headers: req.headers.map((h) => [h.name, h.value] as [string, string]),
    });
    const headers: HttpHeader[] = [];
    res.headers.forEach((value, name) => headers.push({ name, value }));
    const body = new Uint8Array(await res.arrayBuffer());
    const w = new _nv.WireWriter();
    encodeHttpResponseWire(w, {
      status: res.status,
      headers,
      body,
      finalUrl: res.url || req.url,
      protocol: HttpProtocol.Unknown,
      metrics: null,
    });
    return w.toBytes();
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

async function main(): Promise<void> {
  const server = createServer((_req: IncomingMessage, res: ServerResponse) => {
    res.writeHead(200, { 'Content-Type': 'text/plain' });
    res.end('hello-from-ts-example-server');
  });
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const addr = server.address();
  const port = typeof addr === 'object' && addr ? addr.port : 0;

  try {
    _nv.NvServiceRegistry.setDefaultTransport(new FetchHttpTransport());
    // #region quickstart
    const http = new HttpClient();
    const response = await http.send({
      method: HttpMethod.Get,
      url: `http://127.0.0.1:${port}/hello`,
      headers: [{ name: 'X-Client', value: 'nativeview-ts' }],
      body: new Uint8Array(0),
      timeoutMs: 0,
      maxResponseBytes: 0,
      followRedirects: true,
      sessionId: 0n,
      customMethod: null,
      bodySource: null,
      connectTimeoutMs: 0,
      readTimeoutMs: 0,
      redirectPolicyOverride: null,
      cachePolicyOverride: null,
      webOptions: null,
    });
    const body = new TextDecoder().decode(response.body);
    // #endregion quickstart

    if (response.status !== 200 || body !== 'hello-from-ts-example-server') {
      throw new Error(`unexpected HTTP response: ${response.status} ${body}`);
    }
    console.log(`TypeScript HttpClient example passed (${response.status}): ${body}`);
  } finally {
    await new Promise<void>((resolve) => server.close(() => resolve()));
  }
}

await main();
