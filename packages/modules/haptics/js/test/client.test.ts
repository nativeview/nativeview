import { test } from 'node:test';
import assert from 'node:assert/strict';

import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  HapticsClient,
  HapticsMethods,
  HapticStyle,
  ImpactStyle,
  InteractionHaptic,
  NotificationHaptic,
  decodeHapticStyleWire,
  decodeImpactStyleWire,
  decodeInteractionHapticWire,
  decodeNotificationHapticWire,
  registerBrowserHapticsProvider,
} from '../index.ts';

class MockHapticsTransport implements NvServiceTransport {
  readonly log: string[] = [];
  failUnsupported = false;

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== HapticsClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    if (this.failUnsupported) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'no actuator');
    }
    const r = new _nv.WireReader(request);
    switch (methodId) {
      case HapticsMethods.impact: {
        const style = decodeImpactStyleWire(r);
        r.requireEnd();
        this.log.push(`impact:${style}`);
        return new Uint8Array(0);
      }
      case HapticsMethods.notification: {
        const kind = decodeNotificationHapticWire(r);
        r.requireEnd();
        this.log.push(`notification:${kind}`);
        return new Uint8Array(0);
      }
      case HapticsMethods.selection:
        r.requireEnd();
        this.log.push('selection');
        return new Uint8Array(0);
      case HapticsMethods.interaction: {
        const kind = decodeInteractionHapticWire(r);
        r.requireEnd();
        this.log.push(`interaction:${kind}`);
        return new Uint8Array(0);
      }
      case HapticsMethods.prepare: {
        const style = decodeHapticStyleWire(r);
        r.requireEnd();
        this.log.push(`prepare:${style}`);
        return new Uint8Array(0);
      }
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
    if (options?.signal?.aborted) {
      throw new _nv.DirectError(_nv.ModStatus.Cancelled, 'aborted');
    }
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

test('HapticsClient with registerBrowserHapticsProvider invokes navigator.vibrate in process', () => {
  const vibrated: Array<number | number[]> = [];
  const prevNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: {
      vibrate(pattern: number | number[]): boolean {
        vibrated.push(pattern);
        return true;
      },
    },
  });

  try {
    registerBrowserHapticsProvider();
    const client = new HapticsClient();
    client.prepare(HapticStyle.ImpactMedium);
    client.impact(ImpactStyle.Medium);
    client.notification(NotificationHaptic.Success);
    client.selection();
    client.interaction(InteractionHaptic.ToggleOn);

    assert.equal(vibrated.length, 4);
    assert.ok(Array.isArray(vibrated[0]) && vibrated[0].length > 0);
  } finally {
    _nv.NvServiceRegistry.unregisterProvider(HapticsClient.SERVICE_ID);
    if (prevNavigator) {
      Object.defineProperty(globalThis, 'navigator', prevNavigator);
    } else {
      delete (globalThis as { navigator?: unknown }).navigator;
    }
  }
});

test('HapticsClient browser provider reports Unsupported when navigator.vibrate is absent', () => {
  const prevNavigator = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: {},
  });
  try {
    registerBrowserHapticsProvider();
    const client = new HapticsClient();
    assert.throws(
      () => client.impact(ImpactStyle.Light),
      (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.Unsupported,
    );
  } finally {
    _nv.NvServiceRegistry.unregisterProvider(HapticsClient.SERVICE_ID);
    if (prevNavigator) {
      Object.defineProperty(globalThis, 'navigator', prevNavigator);
    } else {
      delete (globalThis as { navigator?: unknown }).navigator;
    }
  }
});

test('HapticsClient.fromTransport over MockHapticsTransport round-trips all methods and errors', () => {
  const tx = new MockHapticsTransport();
  const client = HapticsClient.fromTransport(tx);

  client.prepare(HapticStyle.ImpactHeavy);
  client.impact(ImpactStyle.Heavy);
  client.notification(NotificationHaptic.Warning);
  client.selection();
  client.interaction(InteractionHaptic.LongPress);

  assert.deepEqual(tx.log, ['prepare:4', 'impact:3', 'notification:2', 'selection', 'interaction:3']);

  tx.failUnsupported = true;
  assert.throws(
    () => client.selection(),
    (e: unknown) => e instanceof _nv.DirectError && e.code === _nv.ModStatus.Unsupported,
  );
});
