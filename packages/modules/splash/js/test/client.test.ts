import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DirectError,
  ModStatus,
  NvServiceRegistry,
  WireReader,
  WireWriter,
  type NvServiceTransport,
} from '@nativeview/host';
import {
  SplashClient,
  SplashExitKind,
  SplashMethods,
  SplashState,
  decodeSplashExitWire,
  encodeSplashMetricsWire,
  registerBrowserSplashProvider,
} from '../index.ts';

class MockSplashTransport implements NvServiceTransport {
  state: SplashState = SplashState.Visible;
  preventCalls = 0;

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    assert.equal(serviceId, SplashClient.SERVICE_ID);
    switch (methodId) {
      case SplashMethods.preventAutoHide:
        this.preventCalls += 1;
        return new Uint8Array(0);
      case SplashMethods.hide: {
        const r = new WireReader(request);
        const exit = decodeSplashExitWire(r);
        r.requireEnd();
        if (exit.kind === SplashExitKind.Instant && exit.durationMs !== 0) {
          throw new DirectError(ModStatus.InvalidArg, 'instant requires 0ms');
        }
        this.state = SplashState.Hidden;
        return new Uint8Array(0);
      }
      case SplashMethods.state:
        return new Uint8Array([this.state]);
      case SplashMethods.metrics: {
        const w = new WireWriter();
        encodeSplashMetricsWire(w, {
          visible: this.state !== SplashState.Hidden,
          hasIconRect: true,
          iconX: 135,
          iconY: 362,
          iconWidth: 120,
          iconHeight: 120,
          viewportWidth: 390,
          viewportHeight: 844,
        });
        return w.toBytes();
      }
      default:
        throw new DirectError(ModStatus.Unsupported, 'unknown method');
    }
  }

  invokeAsync(): Promise<Uint8Array> {
    return Promise.reject(new DirectError(ModStatus.Unsupported, 'sync-only'));
  }

  async *events(): AsyncIterable<{ serviceId: number; eventId: number; flags: number; payload: Uint8Array }> {
    // Sync-only service.
  }
}

test('SplashClient with registerBrowserSplashProvider manages #nv-splash DOM overlay', () => {
  const prevDoc = (globalThis as { document?: unknown }).document;
  const prevWin = (globalThis as { window?: unknown }).window;
  let overlayRemoved = false;
  let styleRemoved = false;

  const overlayEl = {
    getAttribute: (name: string) => (name === 'data-nv-splash-hold' ? 'manual' : null),
    remove: () => {
      overlayRemoved = true;
    },
  };
  const styleEl = {
    remove: () => {
      styleRemoved = true;
    },
  };
  const imgEl = {
    getBoundingClientRect: () => ({ left: 135, top: 362, width: 120, height: 120 }),
  };
  (globalThis as { document?: unknown }).document = {
    documentElement: { clientWidth: 390, clientHeight: 844 },
    getElementById: (id: string) => {
      if (id === 'nv-splash' && !overlayRemoved) return overlayEl;
      if (id === 'nv-splash-style' && !styleRemoved) return styleEl;
      if (id === 'nv-splash-image' && !overlayRemoved) return imgEl;
      return null;
    },
  };
  (globalThis as { window?: unknown }).window = { innerWidth: 390, innerHeight: 844 };

  try {
    const provider = registerBrowserSplashProvider();
    const client = new SplashClient();

    assert.equal(client.state(), SplashState.Visible);
    const m = client.metrics();
    assert.equal(m.visible, true);
    assert.equal(m.hasIconRect, true);
    assert.equal(m.iconWidth, 120);

    client.preventAutoHide();
    assert.throws(
      () => client.hide({ kind: SplashExitKind.Instant, durationMs: 25, scaleX1000: 1000 }),
      (err: unknown) => err instanceof DirectError && err.code === ModStatus.InvalidArg,
    );

    client.hide({ kind: SplashExitKind.Instant, durationMs: 0, scaleX1000: 1000 });
    assert.equal(client.state(), SplashState.Hidden);
    assert.equal(overlayRemoved, true);
    assert.equal(styleRemoved, true);
    provider.dispose?.();
  } finally {
    NvServiceRegistry.clear();
    (globalThis as { document?: unknown }).document = prevDoc;
    (globalThis as { window?: unknown }).window = prevWin;
  }
});

test('SplashClient.fromTransport over MockSplashTransport round-trips lifecycle and errors', () => {
  const mock = new MockSplashTransport();
  const client = SplashClient.fromTransport(mock);

  assert.equal(client.state(), SplashState.Visible);
  client.preventAutoHide();
  assert.equal(mock.preventCalls, 1);
  assert.equal(client.metrics().viewportWidth, 390);

  assert.throws(
    () => client.hide({ kind: SplashExitKind.Instant, durationMs: 1, scaleX1000: 1000 }),
    (err: unknown) => err instanceof DirectError && err.code === ModStatus.InvalidArg,
  );

  client.hide({ kind: SplashExitKind.Fade, durationMs: 240, scaleX1000: 1000 });
  assert.equal(client.state(), SplashState.Hidden);
  assert.equal(client.metrics().visible, false);
});
