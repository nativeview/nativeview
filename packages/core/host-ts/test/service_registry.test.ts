import assert from 'node:assert/strict';
import test from 'node:test';
import {
  NV_DIRECT_EVENT_FLAG_RETAINED,
  NvLocalEventHub,
  NvServiceRegistry,
  type NvServiceTransport,
} from '../src/index.ts';

function stubTransport(): NvServiceTransport {
  return {
    invokeSync: () => new Uint8Array(0),
    invokeAsync: async () => new Uint8Array(0),
    async *events() {},
  };
}

test('NvServiceRegistry lazy default provider, explicit override, clear/restore', () => {
  const SVC = 0x7101;
  let calls = 0;
  NvServiceRegistry.restoreDefaults();
  NvServiceRegistry.registerDefaultProviderFactory(SVC, () => {
    calls += 1;
    return { tag: 'default' };
  });
  assert.equal(calls, 0);

  const p1 = NvServiceRegistry.provider<{ tag: string }>(SVC);
  const p2 = NvServiceRegistry.provider<{ tag: string }>(SVC);
  assert.equal(p1?.tag, 'default');
  assert.strictEqual(p1, p2);
  assert.equal(calls, 1);

  NvServiceRegistry.registerProvider(SVC, { tag: 'override' });
  assert.equal(NvServiceRegistry.provider<{ tag: string }>(SVC)?.tag, 'override');
  NvServiceRegistry.unregisterProvider(SVC);
  assert.equal(NvServiceRegistry.provider<{ tag: string }>(SVC)?.tag, 'default');

  NvServiceRegistry.clear();
  assert.equal(NvServiceRegistry.provider(SVC), null);
  NvServiceRegistry.restoreDefaults();
  assert.equal(NvServiceRegistry.provider<{ tag: string }>(SVC)?.tag, 'default');
  NvServiceRegistry.clear();
  NvServiceRegistry.restoreDefaults();
});

test('NvServiceRegistry clearDefaultTransportIf checks identity', () => {
  const txA = stubTransport();
  const txB = stubTransport();
  NvServiceRegistry.setDefaultTransport(txA);
  NvServiceRegistry.clearDefaultTransportIf(txB);
  assert.strictEqual(NvServiceRegistry.defaultTransport(), txA);
  NvServiceRegistry.clearDefaultTransportIf(txA);
  assert.equal(NvServiceRegistry.defaultTransport(), null);
});

test('NvLocalEventHub delivers retained replay and live events', async () => {
  const hub = new NvLocalEventHub();
  hub.emit(0x7102, 1, NV_DIRECT_EVENT_FLAG_RETAINED, new Uint8Array([10, 20]));

  const ac = new AbortController();
  const seen: number[][] = [];
  const consumer = (async () => {
    for await (const ev of hub.events(0x7102, ac.signal)) {
      seen.push(Array.from(ev.payload));
      if (seen.length === 2) break;
    }
  })();
  hub.emit(0x7102, 1, 0, new Uint8Array([30]));
  await consumer;
  assert.deepEqual(seen, [[10, 20], [30]]);
});
