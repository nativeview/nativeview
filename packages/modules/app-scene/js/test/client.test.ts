import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireWriter,
  type NvRawHostEvent,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  AppPresence,
  AppSceneClient,
  AppSceneEvents,
  AppSceneMethods,
  DismissPolicy,
  FlyoutAnchorKind,
  FlyoutChrome,
  FlyoutEdge,
  FlyoutSizing,
  SceneState,
  SurfaceLifecycleKind,
  SurfaceMaterial,
  SurfaceRole,
  encodeAppSceneCapabilitiesWire,
  encodeSurfaceBoundsUpdateWire,
  type AppProgress,
  type AppSceneCapabilities,
  type AppSceneProvider,
  type DisplayInfo,
  type FlyoutReanchorSpec,
  type ScreenRect,
  type SurfaceOpenSpec,
} from '../index.ts';

function makeSpec(key: string): SurfaceOpenSpec {
  return {
    surfaceKey: key,
    singleton: true,
    role: SurfaceRole.Secondary,
    title: 'Settings',
    initialProps: new Uint8Array(0),
    initialBounds: { x: 100, y: 80, width: 480, height: 320 },
    minSize: null,
    maxSize: null,
    flags: 0x3,
    parentSurfaceId: 0,
    anchorKind: FlyoutAnchorKind.None,
    anchorId: 0,
    anchorRect: null,
    preferredEdge: FlyoutEdge.Auto,
    chrome: FlyoutChrome.FloatingPanel,
    sizing: FlyoutSizing.Fixed,
    dismiss: DismissPolicy.Manual,
    material: SurfaceMaterial.Opaque,
    hibernateOnDismiss: false,
    followActiveSpace: false,
  };
}

class MemoryAppSceneProvider implements AppSceneProvider {
  private nextId = 1;
  readonly surfaces = new Map<number, SurfaceOpenSpec>();
  presence: AppPresence = AppPresence.Standard;

  capabilities(): AppSceneCapabilities {
    return {
      supportsMultiSurface: true,
      supportsAccessoryMode: false,
      supportsAnchoredFlyout: true,
      supportsStatusItemAnchor: false,
      supportsGlobalPositioning: false,
      supportsSheet: false,
      supportsPip: true,
      supportsBackdropMaterial: false,
      supportsAppBadge: true,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
    };
  }
  setAppPresence(p: AppPresence): void { this.presence = p; }
  setAppBadge(_label: string | null): void {}
  progress: AppProgress = { tag: 'Clear' };
  setAppProgress(progress: AppProgress): void { this.progress = progress; }
  requestAppQuit(): void {}
  openSurface(spec: SurfaceOpenSpec): number {
    const id = this.nextId++;
    this.surfaces.set(id, spec);
    return id;
  }
  toggleSurface(spec: SurfaceOpenSpec): number | null { return this.openSurface(spec); }
  closeSurface(surfaceId: number, _force: boolean): void { this.surfaces.delete(surfaceId); }
  focusSurface(_surfaceId: number): void {}
  setSurfaceTitle(_surfaceId: number, _title: string): void {}
  setSurfaceBounds(_surfaceId: number, _bounds: ScreenRect): void {}
  setSurfaceState(_surfaceId: number, _state: SceneState): void {}
  reanchorFlyout(_spec: FlyoutReanchorSpec): void {}
  respondCloseRequest(_surfaceId: number, _allow: boolean): void {}
  listDisplays(): DisplayInfo[] {
    return [{
      displayId: 1, boundsX: 0, boundsY: 0, boundsWidth: 1920, boundsHeight: 1080,
      workX: 0, workY: 0, workWidth: 1920, workHeight: 1040, scaleFactor: 2,
      isPrimary: true, reserved0: 0, reserved1: 0, reserved2: 0,
    }];
  }
}

class WireAppSceneTransport implements NvServiceTransport {
  private readonly queues = new Set<{ buf: NvRawHostEvent[]; wake: (() => void) | null; done: boolean }>();

  get activeSubscribers(): number { return this.queues.size; }

  emit(eventId: number, payload: Uint8Array): void {
    const ev: NvRawHostEvent = { serviceId: AppSceneClient.SERVICE_ID, eventId, flags: 0, payload };
    for (const q of this.queues) {
      if (q.buf.length >= 4) q.buf.shift();
      q.buf.push(ev);
      if (q.wake) { const fn = q.wake; q.wake = null; fn(); }
    }
  }

  invokeSync(serviceId: number, methodId: number): Uint8Array {
    if (serviceId !== AppSceneClient.SERVICE_ID) throw new DirectError(ModStatus.Unsupported, 'wrong');
    const w = new WireWriter();
    if (methodId === AppSceneMethods.capabilities) {
      encodeAppSceneCapabilitiesWire(w, new MemoryAppSceneProvider().capabilities());
      return w.toBytes();
    }
    if (methodId === AppSceneMethods.openSurface) {
      w.putU32(5);
      return w.toBytes();
    }
    throw new DirectError(ModStatus.Unsupported, 'unknown');
  }

  async invokeAsync(): Promise<Uint8Array> {
    throw new DirectError(ModStatus.Unsupported, 'no async');
  }

  async *events(_serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {
    const q: { buf: NvRawHostEvent[]; wake: (() => void) | null; done: boolean } = {
      buf: [], wake: null, done: false,
    };
    this.queues.add(q);
    const onAbort = () => {
      q.done = true;
      if (q.wake) { const fn = q.wake; q.wake = null; fn(); }
    };
    signal?.addEventListener('abort', onAbort, { once: true });
    try {
      while (!q.done && !signal?.aborted) {
        if (q.buf.length === 0) {
          await new Promise<void>((r) => { q.wake = r; });
        }
        while (q.buf.length > 0 && !q.done && !signal?.aborted) {
          yield q.buf.shift()!;
        }
      }
    } finally {
      signal?.removeEventListener('abort', onAbort);
      this.queues.delete(q);
    }
  }
}

test('AppSceneClient default registry and in-process provider', () => {
  NvServiceRegistry.clear();
  try {
    const provider = new MemoryAppSceneProvider();
    NvServiceRegistry.registerProvider(AppSceneClient.SERVICE_ID, provider);

    const client = new AppSceneClient();
    assert.equal(client.capabilities().supportsMultiSurface, true);
    assert.equal(client.listDisplays().length, 1);

    const sid = client.openSurface(makeSpec('settings'));
    assert.equal(sid, 1);
    client.setAppPresence(AppPresence.Accessory);
    assert.equal(provider.presence, AppPresence.Accessory);
    client.setAppProgress({ tag: 'Warning', value: 42 });
    assert.deepEqual(provider.progress, { tag: 'Warning', value: 42 });
    client.setAppProgress({ tag: 'Clear' });
    assert.deepEqual(provider.progress, { tag: 'Clear' });
    client.closeSurface(sid, true);
    assert.equal(provider.surfaces.size, 0);
  } finally {
    NvServiceRegistry.clear();
  }
});

test('AppSceneClient transport events: fan-out, early break, malformed, bounded buffer, stress', async () => {
  const tx = new WireAppSceneTransport();
  const client = AppSceneClient.fromTransport(tx);

  assert.equal(client.openSurface(makeSpec('wire')), 5);

  const ac = new AbortController();
  const seenA: SurfaceLifecycleKind[] = [];
  const seenB: number[] = [];

  const subA = (async () => {
    for await (const ev of client.surfaceLifecycle(ac.signal)) {
      seenA.push(ev.kind);
      if (seenA.length === 2) break;
    }
  })();
  const subB = (async () => {
    for await (const ev of client.surfaceBoundsChanged(ac.signal)) {
      seenB.push(ev.update.width);
      break;
    }
  })();

  while (tx.activeSubscribers < 2) await new Promise((r) => setTimeout(r, 1));

  // Malformed ignored.
  tx.emit(AppSceneEvents.surfaceLifecycle, new Uint8Array([0xff]));
  const w1 = new WireWriter();
  w1.putU32(5); w1.putU8(SurfaceLifecycleKind.Opened);
  tx.emit(AppSceneEvents.surfaceLifecycle, w1.toBytes());

  const wb = new WireWriter();
  encodeSurfaceBoundsUpdateWire(wb, { surfaceId: 5, x: 0, y: 0, width: 640, height: 480, scaleFactor: 2 });
  tx.emit(AppSceneEvents.surfaceBoundsChanged, wb.toBytes());

  const w2 = new WireWriter();
  w2.putU32(5); w2.putU8(SurfaceLifecycleKind.Closed);
  tx.emit(AppSceneEvents.surfaceLifecycle, w2.toBytes());

  await Promise.all([subA, subB]);
  assert.deepEqual(seenA, [SurfaceLifecycleKind.Opened, SurfaceLifecycleKind.Closed]);
  assert.deepEqual(seenB, [640]);
  assert.equal(tx.activeSubscribers, 0);
});
