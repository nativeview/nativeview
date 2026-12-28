import { test } from 'node:test';
import assert from 'node:assert/strict';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  createVideoHost,
  decodeVideoPlayerConfigWire,
  encodeVideoCapabilitiesWire,
  encodeVideoPlaybackSnapshotWire,
  VideoClient,
  VideoEvents,
  VideoMethods,
  VideoPlaybackState,
  type HybridVideoEvents,
  type VideoProvider,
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

class MemoryVideoTransport implements NvServiceTransport {
  private readonly channels = new Set<_nv.NvEventChannel<NvRawHostEvent>>();
  private readonly host: VideoProvider;
  readonly maxBuffer: number;
  disposedCount = 0;

  constructor(host: VideoProvider, maxBuffer = 0) {
    this.host = host;
    this.maxBuffer = maxBuffer;
  }

  get activeSubscribers(): number {
    return this.channels.size;
  }

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== VideoClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const r = new _nv.WireReader(request);
    const w = new _nv.WireWriter();
    if (methodId === VideoMethods.capabilities) {
      encodeVideoCapabilitiesWire(w, this.host.capabilities(1n));
    } else if (methodId === VideoMethods.createSession) {
      w.putU32(this.host.createSession(1n, decodeVideoPlayerConfigWire(r)));
    } else if (methodId === VideoMethods.closeSession) {
      this.host.closeSession(1n, r.readU32());
    } else if (methodId === VideoMethods.play) {
      this.host.play(1n, r.readU32());
    } else if (methodId === VideoMethods.pause) {
      this.host.pause(1n, r.readU32());
    } else if (methodId === VideoMethods.seekMs) {
      this.host.seekMs(1n, r.readU32(), r.readU64());
    } else if (methodId === VideoMethods.setMuted) {
      this.host.setMuted(1n, r.readU32(), r.readBool());
    } else if (methodId === VideoMethods.setPlaybackRate) {
      this.host.setPlaybackRate(1n, r.readU32(), r.readF32());
    } else if (methodId === VideoMethods.playbackState) {
      encodeVideoPlaybackSnapshotWire(w, this.host.playbackState(1n, r.readU32()));
    } else {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
    return w.toBytes();
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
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
    if (serviceId === VideoClient.SERVICE_ID && !signal?.aborted) {
      this.channels.add(ch);
    }
    return ch;
  }

  emitRaw(eventId: number, payload: Uint8Array): void {
    const ev: NvRawHostEvent = { serviceId: VideoClient.SERVICE_ID, eventId, flags: 0, payload };
    for (const ch of [...this.channels]) ch.push(ev);
  }

  emitProgress(sid: number, posMs: bigint, durMs: bigint, bufMs: bigint): void {
    const w = new _nv.WireWriter();
    w.putU32(sid);
    w.putU64(posMs);
    w.putU64(durMs);
    w.putU64(bufMs);
    this.emitRaw(VideoEvents.progress, w.toBytes());
  }

  emitState(sid: number, state: VideoPlaybackState): void {
    const w = new _nv.WireWriter();
    w.putU32(sid);
    w.putU8(state);
    this.emitRaw(VideoEvents.stateChanged, w.toBytes());
  }
}

test('VideoClient default registry and in-process browser host', () => {
  const noopEvents: HybridVideoEvents = {
    ready: () => _nv.ModStatus.Ok,
    stateChanged: () => _nv.ModStatus.Ok,
    progress: () => _nv.ModStatus.Ok,
    ended: () => _nv.ModStatus.Ok,
    error: () => _nv.ModStatus.Ok,
    pipChanged: () => _nv.ModStatus.Ok,
  };
  const host = createVideoHost(noopEvents, makeHostRuntime());
  _nv.NvServiceRegistry.registerProvider(VideoClient.SERVICE_ID, host);
  try {
    const client = new VideoClient();
    assert.equal(client.capabilities().supported, true);
    const sid = client.createSession({
      sourceUri: 'https://example.com/clip.mp4',
      autoplay: false,
      muted: true,
      looping: false,
      allowBackgroundAudio: false,
      volume: 0.5,
      playbackRate: 1.25,
      progressIntervalMs: 250,
    });
    const snap = client.playbackState(sid);
    assert.equal(snap.muted, true);
    assert.equal(snap.playbackRate, 1.25);

    assert.throws(
      () => client.setPlaybackRate(sid, 0),
      (err: unknown) => err instanceof _nv.DirectError && err.code === _nv.ModStatus.InvalidArg,
    );
    client.closeSession(sid);
  } finally {
    _nv.NvServiceRegistry.unregisterProvider(VideoClient.SERVICE_ID);
    host.dispose?.();
  }
});

test('VideoClient transport events: fan-out, early break, malformed, bounded buffer, stress', async () => {
  const noopEvents: HybridVideoEvents = {
    ready: () => _nv.ModStatus.Ok,
    stateChanged: () => _nv.ModStatus.Ok,
    progress: () => _nv.ModStatus.Ok,
    ended: () => _nv.ModStatus.Ok,
    error: () => _nv.ModStatus.Ok,
    pipChanged: () => _nv.ModStatus.Ok,
  };
  const host = createVideoHost(noopEvents, makeHostRuntime());
  const tx = new MemoryVideoTransport(host);
  const client = VideoClient.fromTransport(tx);

  const sid = client.createSession({
    sourceUri: 'https://example.com/clip.mp4',
    autoplay: false,
    muted: false,
    looping: false,
    allowBackgroundAudio: false,
    volume: 1.0,
    playbackRate: 1.0,
    progressIntervalMs: 250,
  });

  const seenA: bigint[] = [];
  const seenB: bigint[] = [];
  const states: VideoPlaybackState[] = [];
  const acB = new AbortController();

  const pA = (async () => {
    for await (const ev of client.progress()) {
      seenA.push(ev.positionMs);
      if (seenA.length === 1) break;
    }
  })();
  const pB = (async () => {
    for await (const ev of client.progress(acB.signal)) {
      seenB.push(ev.positionMs);
      if (seenB.length === 2) acB.abort();
    }
  })();
  const pSt = (async () => {
    for await (const ev of client.stateChanged()) {
      states.push(ev.state);
      if (states.length === 1) break;
    }
  })();

  assert.equal(tx.activeSubscribers, 3);
  tx.emitRaw(VideoEvents.progress, new Uint8Array([0xff]));
  tx.emitProgress(sid, 1000n, 60000n, 10000n);
  tx.emitState(sid, VideoPlaybackState.Playing);
  tx.emitProgress(sid, 2000n, 60000n, 20000n);
  await Promise.all([pA, pB, pSt]);

  assert.deepEqual(seenA, [1000n]);
  assert.deepEqual(seenB, [1000n, 2000n]);
  assert.deepEqual(states, [VideoPlaybackState.Playing]);
  assert.equal(tx.activeSubscribers, 0);

  // Bounded buffer + stress
  const boundedTx = new MemoryVideoTransport(host, 2);
  const ch = boundedTx.events(VideoClient.SERVICE_ID);
  for (let i = 1; i <= 5; i += 1) boundedTx.emitProgress(sid, BigInt(i * 1000), 60000n, 20000n);
  assert.equal(ch.droppedCount, 3);
  ch.close();

  const sharedAc = new AbortController();
  for (let i = 0; i < 200; i += 1) {
    const c = boundedTx.events(VideoClient.SERVICE_ID, sharedAc.signal);
    c.close();
  }
  sharedAc.abort();
  assert.equal(boundedTx.activeSubscribers, 0);
  client.closeSession(sid);
  host.dispose?.();
});
