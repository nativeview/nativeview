import { test } from 'node:test';
import assert from 'node:assert/strict';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  AppClipOverlayPosition,
  LinkingClient,
  LinkingEvents,
  LinkingMethods,
  registerBrowserLinkingProvider,
} from '../index.ts';

class MockLinkingTransport implements NvServiceTransport {
  readonly opened: string[] = [];
  readonly pending: string[] = [];
  private readonly channels = new Set<_nv.NvEventChannel<NvRawHostEvent>>();
  readonly maxBuffer: number;
  disposedCount = 0;

  constructor(maxBuffer = 0) {
    this.maxBuffer = maxBuffer;
  }

  get activeSubscribers(): number {
    return this.channels.size;
  }

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== LinkingClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    switch (methodId) {
      case LinkingMethods.openUrl: {
        const url = _nv.decodeUtf8Strict(request);
        if (!url || url.startsWith('javascript:')) {
          throw new _nv.DirectError(_nv.ModStatus.InvalidArg, 'disallowed url');
        }
        this.opened.push(url);
        return new Uint8Array(0);
      }
      case LinkingMethods.canOpenUrl: {
        const url = _nv.decodeUtf8Strict(request);
        const w = new _nv.WireWriter();
        w.putBool(url.startsWith('https://') || url.startsWith('nvdemo://'));
        return w.toBytes();
      }
      case LinkingMethods.takePendingUrl: {
        const next = this.pending.shift();
        if (next === undefined) return new Uint8Array([0]);
        const b = _nv.encodeUtf8Strict(next);
        const out = new Uint8Array(1 + b.length);
        out[0] = 1;
        out.set(b, 1);
        return out;
      }
      case LinkingMethods.isAppClip: {
        const w = new _nv.WireWriter();
        w.putBool(false);
        return w.toBytes();
      }
      case LinkingMethods.presentAppClipOverlay:
      case LinkingMethods.dismissAppClipOverlay:
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'not iOS');
      default:
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
  }

  async invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: { signal?: AbortSignal },
  ): Promise<Uint8Array> {
    if (options?.signal?.aborted) throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');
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
    if (serviceId === LinkingClient.SERVICE_ID && !signal?.aborted) {
      this.channels.add(ch);
    }
    return ch;
  }

  emitRaw(eventId: number, payload = new Uint8Array(0)): void {
    const ev: NvRawHostEvent = {
      serviceId: LinkingClient.SERVICE_ID,
      eventId,
      flags: 0,
      payload,
    };
    for (const ch of [...this.channels]) ch.push(ev);
  }

  enqueueAndWake(url: string): void {
    this.pending.push(url);
    this.emitRaw(LinkingEvents.urlReceived);
  }
}

test('LinkingClient with registerBrowserLinkingProvider calls window.open in process', () => {
  const opened: Array<[string, string, string]> = [];
  const prevWindow = Object.getOwnPropertyDescriptor(globalThis, 'window');
  Object.defineProperty(globalThis, 'window', {
    configurable: true,
    value: {
      open(url: string, target: string, features: string) {
        opened.push([url, target, features]);
        return null;
      },
    },
  });

  try {
    registerBrowserLinkingProvider();
    const client = new LinkingClient();
    assert.equal(client.canOpenUrl('https://nativeview.dev'), true);
    client.openUrl('https://nativeview.dev/docs');
    assert.deepEqual(opened, [['https://nativeview.dev/docs', '_blank', 'noopener,noreferrer']]);
    assert.equal(client.isAppClip(), false);
    assert.throws(
      () => client.presentAppClipOverlay(AppClipOverlayPosition.Bottom),
      (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.Unsupported,
    );
  } finally {
    _nv.NvServiceRegistry.unregisterProvider(LinkingClient.SERVICE_ID);
    if (prevWindow) {
      Object.defineProperty(globalThis, 'window', prevWindow);
    } else {
      delete (globalThis as { window?: unknown }).window;
    }
  }
});

test('LinkingClient over MockLinkingTransport covers fan-out, early break, AbortSignal, malformed payloads, buffering, and stress', async () => {
  const tx = new MockLinkingTransport();
  const client = LinkingClient.fromTransport(tx);

  assert.equal(client.canOpenUrl('https://nativeview.dev'), true);
  client.openUrl('https://nativeview.dev');
  assert.deepEqual(tx.opened, ['https://nativeview.dev']);

  let wakesA = 0;
  let wakesB = 0;
  const acB = new AbortController();
  const pA = (async () => {
    for await (const _ev of client.urlReceived()) {
      wakesA += 1;
      if (wakesA === 1) break;
    }
  })();
  const pB = (async () => {
    for await (const _ev of client.urlReceived(acB.signal)) {
      wakesB += 1;
      if (wakesB === 2) acB.abort();
    }
  })();

  assert.equal(tx.activeSubscribers, 2);
  // Malformed non-empty payload must be dropped silently.
  tx.emitRaw(LinkingEvents.urlReceived, new Uint8Array([0xff]));
  tx.enqueueAndWake('nvdemo://one');
  tx.enqueueAndWake('nvdemo://two');

  await Promise.all([pA, pB]);
  assert.equal(wakesA, 1);
  assert.equal(wakesB, 2);
  assert.equal(client.takePendingUrl(), 'nvdemo://one');
  assert.equal(client.takePendingUrl(), 'nvdemo://two');
  assert.equal(client.takePendingUrl(), null);
  assert.equal(tx.activeSubscribers, 0);
  assert.equal(tx.disposedCount, 2);

  // Bounded maxBuffer drop-oldest + stress loop.
  const boundedTx = new MockLinkingTransport(2);
  const ch = boundedTx.events(LinkingClient.SERVICE_ID);
  for (let i = 0; i < 5; i += 1) boundedTx.emitRaw(LinkingEvents.urlReceived);
  assert.equal(ch.droppedCount, 3);
  assert.equal(ch.bufferedCount, 2);
  ch.close();

  const sharedAc = new AbortController();
  for (let i = 0; i < 200; i += 1) {
    const c = boundedTx.events(LinkingClient.SERVICE_ID, sharedAc.signal);
    boundedTx.emitRaw(LinkingEvents.urlReceived);
    c.close();
  }
  sharedAc.abort();
  assert.equal(boundedTx.activeSubscribers, 0);
});
