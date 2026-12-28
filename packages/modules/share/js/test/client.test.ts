import { test } from 'node:test';
import assert from 'node:assert/strict';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  ShareClient,
  ShareMethods,
  ShareOutcome,
  decodeSharePayloadWire,
  encodeShareResultWire,
  registerBrowserShareProvider,
  type SharePayload,
} from '../index.ts';

class MockShareTransport implements NvServiceTransport {
  readonly shared: SharePayload[] = [];

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== ShareClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    if (methodId === ShareMethods.canShare) {
      const w = new _nv.WireWriter();
      w.putBool(true);
      return w.toBytes();
    }
    if (methodId === ShareMethods.share) {
      const r = new _nv.WireReader(request);
      const payload = decodeSharePayloadWire(r);
      r.requireEnd();
      if (!payload.text && !payload.url && payload.filePaths.length === 0 && !payload.attachment) {
        throw new _nv.DirectError(_nv.ModStatus.InvalidArg, 'empty payload');
      }
      this.shared.push(payload);
      const w = new _nv.WireWriter();
      encodeShareResultWire(w, { outcome: ShareOutcome.Completed, activityType: 'mock.ts.share' });
      return w.toBytes();
    }
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: { signal?: AbortSignal },
  ): Promise<Uint8Array> {
    if (options?.signal?.aborted) {
      throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');
    }
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

test('ShareClient with registerBrowserShareProvider invokes navigator.share and handles AbortError/validation', async () => {
  const calls: ShareData[] = [];
  let failWith: Error | null = null;
  const prevNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: {
      canShare: () => true,
      async share(data: ShareData): Promise<void> {
        calls.push(data);
        if (failWith) throw failWith;
      },
    },
  });

  try {
    registerBrowserShareProvider();
    const client = new ShareClient();
    assert.equal(client.canShare(), true);

    const res = await client.share({
      title: 'NativeView',
      text: 'Hello TypeScript',
      url: 'https://nativeview.dev',
      filePaths: [],
      attachment: null, subject: null,
    });
    assert.equal(res.outcome, ShareOutcome.Completed);
    assert.equal(res.activityType, 'web.share');
    assert.equal(calls.length, 1);

    failWith = Object.assign(new Error('user dismissed'), { name: 'AbortError' });
    const dismissed = await client.share({
      title: null,
      text: 'Dismissed',
      url: null,
      filePaths: [],
      attachment: null, subject: null,
    });
    assert.equal(dismissed.outcome, ShareOutcome.Dismissed);
    assert.equal(dismissed.activityType, null);
    failWith = null;

    await assert.rejects(
      () => client.share({ title: null, text: null, url: 'javascript:alert(1)', filePaths: [], attachment: null, subject: null }),
      (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.InvalidArg,
    );

    const ac = new AbortController();
    ac.abort();
    await assert.rejects(
      () => client.share({ title: null, text: 'aborted', url: null, filePaths: [], attachment: null, subject: null }, { signal: ac.signal }),
      (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.Cancelled,
    );
  } finally {
    _nv.NvServiceRegistry.unregisterProvider(ShareClient.SERVICE_ID);
    if (prevNavigator) {
      Object.defineProperty(globalThis, 'navigator', prevNavigator);
    } else {
      delete (globalThis as { navigator?: unknown }).navigator;
    }
  }
});

test('ShareClient.fromTransport over MockShareTransport round-trips payloads, AbortSignal, and errors', async () => {
  const tx = new MockShareTransport();
  const client = ShareClient.fromTransport(tx);

  assert.equal(client.canShare(), true);
  const res = await client.share({
    title: 'Wire Share',
    text: 'Check this out',
    url: 'https://nativeview.dev',
    filePaths: ['/tmp/doc.pdf'],
    attachment: null, subject: 'Doc',
  });
  assert.equal(res.outcome, ShareOutcome.Completed);
  assert.equal(res.activityType, 'mock.ts.share');
  assert.deepEqual(tx.shared[0]?.filePaths, ['/tmp/doc.pdf']);

  const attachment = { name: 'bytes.bin', mimeType: 'application/octet-stream', data: Uint8Array.of(0, 255) };
  await client.share({ attachment, title: null, text: null, url: null, filePaths: [], subject: null });
  assert.deepEqual(tx.shared[1]?.attachment, attachment);

  const ac = new AbortController();
  ac.abort();
  await assert.rejects(
    () => client.share({ title: null, text: 'x', url: null, filePaths: [], attachment: null, subject: null }, { signal: ac.signal }),
    (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.Cancelled,
  );
});
