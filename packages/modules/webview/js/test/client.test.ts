import { test } from 'node:test';
import assert from 'node:assert/strict';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  createWebViewHost,
  decodeWebViewConfigWire,
  encodeWebViewCapabilitiesWire,
  WebViewClient,
  WebViewEvents,
  WebViewMethods,
  type HybridWebViewEvents,
  type WebViewProvider,
} from '../index.ts';

function makeHostRuntime(): _nv.HybridHostRuntime {
  return {
    ..._nv.ModStatus,
    fail: (code, msg) => Object.assign(new Error(msg), { code }),
    fromDomError: (err, fallback) => Object.assign(new Error(String(err)), { code: fallback }),
    utf8ByteLen: _nv.utf8ByteLen,
    ownedSession: _nv.ownedSession,
  };
}

class MemoryWebViewTransport implements NvServiceTransport {
  private readonly channels = new Set<_nv.NvEventChannel<NvRawHostEvent>>();
  private readonly host: WebViewProvider;
  readonly maxBuffer: number;
  disposedCount = 0;

  constructor(host: WebViewProvider, maxBuffer = 0) {
    this.host = host;
    this.maxBuffer = maxBuffer;
  }

  get activeSubscribers(): number {
    return this.channels.size;
  }

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== WebViewClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const r = new _nv.WireReader(request);
    const w = new _nv.WireWriter();
    if (methodId === WebViewMethods.capabilities) {
      encodeWebViewCapabilitiesWire(w, this.host.capabilities(1n));
    } else if (methodId === WebViewMethods.createSession) {
      w.putU32(this.host.createSession(1n, decodeWebViewConfigWire(r)));
    } else if (methodId === WebViewMethods.closeSession) {
      this.host.closeSession(1n, r.readU32());
    } else if (methodId === WebViewMethods.navigate) {
      this.host.navigate(1n, r.readU32(), r.readStr());
    } else if (methodId === WebViewMethods.currentUrl) {
      return new TextEncoder().encode(this.host.currentUrl(1n, r.readU32()));
    } else {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
    return w.toBytes();
  }

  async invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: { signal?: AbortSignal },
  ): Promise<Uint8Array> {
    if (options?.signal?.aborted) throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');
    if (methodId === WebViewMethods.evaluateScript) {
      const r = new _nv.WireReader(request);
      r.readU32();
      return new TextEncoder().encode(`eval:${r.readStr()}`);
    }
    return this.invokeSync(serviceId, methodId, request);
  }

  events(serviceId: number, signal?: AbortSignal): _nv.NvEventChannel<NvRawHostEvent> {
    let ch!: _nv.NvEventChannel<NvRawHostEvent>;
    ch = new _nv.NvEventChannel<NvRawHostEvent>(
      () => {
        if (this.channels.delete(ch)) this.disposedCount += 1;
      },
      signal,
      { maxBuffer: this.maxBuffer },
    );
    if (serviceId === WebViewClient.SERVICE_ID && !signal?.aborted) {
      this.channels.add(ch);
    }
    return ch;
  }

  emitRaw(eventId: number, payload: Uint8Array): void {
    const ev: NvRawHostEvent = { serviceId: WebViewClient.SERVICE_ID, eventId, flags: 0, payload };
    for (const ch of [...this.channels]) ch.push(ev);
  }

  emitLoadEnd(sid: number, url: string): void {
    const w = new _nv.WireWriter();
    w.putU32(sid);
    w.putStr(url);
    w.putBool(true);
    w.putBool(false);
    this.emitRaw(WebViewEvents.loadEnd, w.toBytes());
  }

  emitMessage(sid: number, body: string): void {
    const w = new _nv.WireWriter();
    w.putU32(sid);
    w.putStr(body);
    this.emitRaw(WebViewEvents.message, w.toBytes());
  }
}

test('WebViewClient default registry and in-process browser host', () => {
  const noopEvents: HybridWebViewEvents = {
    loadStart: () => _nv.ModStatus.Ok,
    loadEnd: () => _nv.ModStatus.Ok,
    error: () => _nv.ModStatus.Ok,
    message: () => _nv.ModStatus.Ok,
  };
  const host = createWebViewHost(noopEvents, makeHostRuntime());
  _nv.NvServiceRegistry.registerProvider(WebViewClient.SERVICE_ID, host);
  try {
    const client = new WebViewClient();
    assert.equal(client.capabilities().supported, true);
    const sid = client.createSession({
      initialUrl: 'https://example.com/',
      allowsBackForward: true,
      javascriptEnabled: true,
      userAgent: null,
      dataPartition: null,
      ephemeral: false,
    });
    assert.equal(client.currentUrl(sid), 'https://example.com/');
    assert.throws(
      () => client.navigate(sid, 'javascript:alert(1)'),
      (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.InvalidArg,
    );
    client.closeSession(sid);
  } finally {
    _nv.NvServiceRegistry.unregisterProvider(WebViewClient.SERVICE_ID);
    host.dispose?.();
  }
});

test('WebViewClient transport events: fan-out, early break, malformed, bounded buffer, stress', async () => {
  const noopEvents: HybridWebViewEvents = {
    loadStart: () => _nv.ModStatus.Ok,
    loadEnd: () => _nv.ModStatus.Ok,
    error: () => _nv.ModStatus.Ok,
    message: () => _nv.ModStatus.Ok,
  };
  const host = createWebViewHost(noopEvents, makeHostRuntime());
  const tx = new MemoryWebViewTransport(host);
  const client = WebViewClient.fromTransport(tx);

  const sid = client.createSession({
    initialUrl: 'https://example.com/',
    allowsBackForward: true,
    javascriptEnabled: true,
    userAgent: null,
    dataPartition: null,
    ephemeral: false,
  });
  assert.equal(await client.evaluateScript(sid, '1+1'), 'eval:1+1');

  const seenA: string[] = [];
  const seenB: string[] = [];
  const msgs: string[] = [];
  const acB = new AbortController();

  const pA = (async () => {
    for await (const ev of client.loadEnd()) {
      seenA.push(ev.url);
      if (seenA.length === 1) break;
    }
  })();
  const pB = (async () => {
    for await (const ev of client.loadEnd(acB.signal)) {
      seenB.push(ev.url);
      if (seenB.length === 2) acB.abort();
    }
  })();
  const pM = (async () => {
    for await (const ev of client.message()) {
      msgs.push(ev.body);
      if (msgs.length === 1) break;
    }
  })();

  assert.equal(tx.activeSubscribers, 3);
  tx.emitRaw(WebViewEvents.loadEnd, new Uint8Array([0xff]));
  tx.emitLoadEnd(sid, 'https://example.com/1');
  tx.emitMessage(sid, 'pong');
  tx.emitLoadEnd(sid, 'https://example.com/2');
  await Promise.all([pA, pB, pM]);

  assert.deepEqual(seenA, ['https://example.com/1']);
  assert.deepEqual(seenB, ['https://example.com/1', 'https://example.com/2']);
  assert.deepEqual(msgs, ['pong']);
  assert.equal(tx.activeSubscribers, 0);

  const boundedTx = new MemoryWebViewTransport(host, 2);
  const ch = boundedTx.events(WebViewClient.SERVICE_ID);
  for (let i = 1; i <= 5; i += 1) boundedTx.emitMessage(sid, `m${i}`);
  assert.equal(ch.droppedCount, 3);
  ch.close();

  const sharedAc = new AbortController();
  for (let i = 0; i < 200; i += 1) {
    const c = boundedTx.events(WebViewClient.SERVICE_ID, sharedAc.signal);
    c.close();
  }
  sharedAc.abort();
  assert.equal(boundedTx.activeSubscribers, 0);
  client.closeSession(sid);
  host.dispose?.();
});
