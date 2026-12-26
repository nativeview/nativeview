import { test } from 'node:test';
import assert from 'node:assert/strict';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  createMediaPickerHost,
  EmbeddedCloseReason,
  encodeMediaPickerCapabilitiesWire,
  encodePickedMediaWire,
  MediaCameraFacing,
  MediaCaptureMode,
  MediaFilter,
  MediaKind,
  MediaPickerClient,
  MediaPickerEvents,
  MediaPickerMethods,
  type PickedMedia,
} from '../index.ts';

function sampleItem(id: string): PickedMedia {
  return {
    assetId: id,
    uriOrPath: `blob:test/${id}.jpg`,
    mimeType: 'image/jpeg',
    kind: MediaKind.Image,
    width: 1200,
    height: 900,
    durationMs: 0n,
    fileSizeBytes: 2048n,
    thumbnailUri: `blob:test/${id}.jpg`,
  };
}

class MemoryMediaPickerTransport implements NvServiceTransport {
  private readonly channels = new Set<_nv.NvEventChannel<NvRawHostEvent>>();
  readonly maxBuffer: number;
  disposedCount = 0;
  private nextId = 10;

  constructor(maxBuffer = 0) {
    this.maxBuffer = maxBuffer;
  }

  get activeSubscribers(): number {
    return this.channels.size;
  }

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== MediaPickerClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === MediaPickerMethods.capabilities) {
      encodeMediaPickerCapabilitiesWire(w, {
        supportsPhotoPicker: true,
        supportsEmbeddedPicker: true,
        supportsSystemCamera: true,
        supportsVideo: true,
        supportsMultiSelect: true,
        supportsOrderedSelection: false,
        reserved0: 0,
        reserved1: 0,
      });
    } else if (methodId === MediaPickerMethods.openEmbedded) {
      w.putU32(this.nextId++);
    } else if (
      methodId === MediaPickerMethods.updateEmbedded ||
      methodId === MediaPickerMethods.deselectItems ||
      methodId === MediaPickerMethods.closeEmbedded
    ) {
      const r = new _nv.WireReader(request);
      if (r.readU32() === 0) throw new _nv.DirectError(_nv.ModStatus.NotFound, 'not found');
    } else {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
    return w.toBytes();
  }

  async invokeAsync(
    serviceId: number,
    methodId: number,
    _request: Uint8Array,
    options?: { signal?: AbortSignal },
  ): Promise<Uint8Array> {
    if (options?.signal?.aborted) {
      throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');
    }
    if (serviceId !== MediaPickerClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const w = new _nv.WireWriter();
    if (methodId === MediaPickerMethods.pickMedia) {
      w.putLen(1);
      encodePickedMediaWire(w, sampleItem('ts-wire-1'));
    } else if (methodId === MediaPickerMethods.captureMedia) {
      w.putBool(true);
      encodePickedMediaWire(w, sampleItem('ts-cap-1'));
    } else {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown async method');
    }
    return w.toBytes();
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
    if (serviceId === MediaPickerClient.SERVICE_ID && !signal?.aborted) {
      this.channels.add(ch);
    }
    return ch;
  }

  emitRaw(eventId: number, payload: Uint8Array): void {
    const ev: NvRawHostEvent = {
      serviceId: MediaPickerClient.SERVICE_ID,
      eventId,
      flags: 0,
      payload,
    };
    for (const ch of [...this.channels]) ch.push(ev);
  }

  emitSelection(pickerId: number, items: PickedMedia[]): void {
    const w = new _nv.WireWriter();
    w.putU32(pickerId);
    w.putLen(items.length);
    for (const it of items) encodePickedMediaWire(w, it);
    this.emitRaw(MediaPickerEvents.selectionChanged, w.toBytes());
  }

  emitClosed(pickerId: number, reason: EmbeddedCloseReason): void {
    const w = new _nv.WireWriter();
    w.putU32(pickerId);
    w.putU8(reason);
    this.emitRaw(MediaPickerEvents.embeddedClosed, w.toBytes());
  }
}

test('MediaPickerClient default registry and in-process browser provider', async () => {
  const tx = new MemoryMediaPickerTransport();
  const host = createMediaPickerHost(
    {
      selectionChanged: (_s, pid, items) => (tx.emitSelection(pid, items), _nv.ModStatus.Ok),
      embeddedClosed: (_s, pid, reason) => (tx.emitClosed(pid, reason), _nv.ModStatus.Ok),
      error: () => _nv.ModStatus.Ok,
    },
    _nv.createHybridHostRuntime(),
  );

  _nv.NvServiceRegistry.registerProvider(MediaPickerClient.SERVICE_ID, host);
  _nv.NvServiceRegistry.setDefaultTransport(tx);
  try {
    const client = new MediaPickerClient();
    const caps = client.capabilities();
    assert.equal(caps.supportsPhotoPicker, false);
    assert.equal(caps.supportsMultiSelect, true);

    const pid = client.openEmbedded({
      filter: MediaFilter.Images,
      maxSelection: 4,
      orderedSelection: true,
      continuousSelection: true,
      showSearchBar: false,
      showAlbums: false,
      accentColorRgba: 0,
      preselectedAssetIds: [],
    });
    assert.ok(pid > 0);

    const ac = new AbortController();
    const closedPromise = (async () => {
      for await (const ev of client.embeddedClosed(ac.signal)) {
        ac.abort();
        return ev;
      }
      return null;
    })();
    client.closeEmbedded(pid);
    const closedEv = await closedPromise;
    assert.equal(closedEv?.pickerId, pid);
    assert.equal(closedEv?.reason, EmbeddedCloseReason.Programmatic);

    // Pre-aborted AbortSignal rejects with ModStatus.Cancelled
    const preAborted = new AbortController();
    preAborted.abort();
    await assert.rejects(
      () => client.pickMedia({
        filter: MediaFilter.Images,
        maxSelection: 1,
        orderedSelection: false,
        includeThumbnails: false,
        preselectedAssetIds: [],
      }, { signal: preAborted.signal }),
      (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.Cancelled,
    );
  } finally {
    _nv.NvServiceRegistry.unregisterProvider(MediaPickerClient.SERVICE_ID);
    _nv.NvServiceRegistry.setDefaultTransport(null);
  }
});

test('MediaPickerClient transport events: fan-out, early break, malformed, bounded buffer, stress', async () => {
  const tx = new MemoryMediaPickerTransport();
  const client = MediaPickerClient.fromTransport(tx);

  const picked = await client.pickMedia({
    filter: MediaFilter.Images,
    maxSelection: 2,
    orderedSelection: false,
    includeThumbnails: false,
    preselectedAssetIds: [],
  });
  assert.equal(picked[0]?.assetId, 'ts-wire-1');

  const cap = await client.captureMedia({
    mode: MediaCaptureMode.Photo,
    facing: MediaCameraFacing.Back,
    maxVideoDurationSecs: 0,
  });
  assert.equal(cap?.assetId, 'ts-cap-1');

  const seenA: number[] = [];
  const seenB: number[] = [];
  const acB = new AbortController();

  const pA = (async () => {
    for await (const ev of client.selectionChanged()) {
      seenA.push(ev.pickerId);
      if (seenA.length === 1) break;
    }
  })();
  const pB = (async () => {
    for await (const ev of client.selectionChanged(acB.signal)) {
      seenB.push(ev.pickerId);
      if (seenB.length === 2) acB.abort();
    }
  })();

  assert.equal(tx.activeSubscribers, 2);
  tx.emitRaw(MediaPickerEvents.selectionChanged, new Uint8Array([0xff, 0x00]));
  tx.emitSelection(1, [sampleItem('a')]);
  tx.emitSelection(2, [sampleItem('b')]);
  await Promise.all([pA, pB]);

  assert.deepEqual(seenA, [1]);
  assert.deepEqual(seenB, [1, 2]);
  assert.equal(tx.activeSubscribers, 0);

  // Bounded buffer stress
  const boundedTx = new MemoryMediaPickerTransport(2);
  const ch = boundedTx.events(MediaPickerClient.SERVICE_ID);
  for (let i = 1; i <= 5; i += 1) boundedTx.emitSelection(i, []);
  assert.equal(ch.droppedCount, 3);
  ch.close();

  const sharedAc = new AbortController();
  for (let i = 0; i < 200; i += 1) {
    const c = boundedTx.events(MediaPickerClient.SERVICE_ID, sharedAc.signal);
    c.close();
  }
  sharedAc.abort();
  assert.equal(boundedTx.activeSubscribers, 0);
});
