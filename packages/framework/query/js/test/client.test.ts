import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import * as nv from '@nativeview/host';
import {
  QueryClient,
  QueryClientHandle,
  QueryEntryState,
  loadQueryWasm,
  registerQueryRouter,
  tryResolveQueryWasmBytes,
  type LoadedQueryModule,
  type QuerySlotsChangedEvent,
} from '../index.ts';

const enc = new TextEncoder();
const dec = new TextDecoder();

function startRpcServer(): Promise<{ server: http.Server; baseUrl: string; close: () => Promise<void> }> {
  return new Promise((resolve) => {
    const timers = new Set<ReturnType<typeof setTimeout>>();
    const server = http.createServer((req, res) => {
      const chunks: Uint8Array[] = [];
      req.on('data', (c: Uint8Array) => chunks.push(c));
      req.on('end', () => {
        const path = req.url ?? '';
        if (path.includes('SlowProc')) {
          const timer = setTimeout(() => {
            timers.delete(timer);
            try {
              res.writeHead(200, { 'Content-Type': 'application/cbor' });
              res.end(enc.encode('slow-done'));
            } catch {}
          }, 500);
          timers.add(timer);
          req.on('close', () => {
            clearTimeout(timer);
            timers.delete(timer);
          });
        } else if (path.includes('UpdateUser')) {
          res.writeHead(200, {
            'Content-Type': 'application/cbor',
            'Nv-Invalidate': 'users',
          });
          res.end(enc.encode('updated-ts'));
        } else {
          res.writeHead(200, { 'Content-Type': 'application/cbor' });
          res.end(enc.encode('user:alice-ts'));
        }
      });
    });
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address() as { port: number };
      const close = async (): Promise<void> => {
        for (const t of timers) clearTimeout(t);
        timers.clear();
        server.closeAllConnections?.();
        await new Promise<void>((r) => server.close(() => r()));
      };
      resolve({ server, baseUrl: `http://127.0.0.1:${addr.port}`, close });
    });
  });
}

test('QueryClient live WASM runs async fetch, runAction invalidation, NV0Q dehydrate/hydrate, cancel, RAII handles, and slotsChanged fan-out/stress', async (t) => {
  const wasmBytes = await tryResolveQueryWasmBytes();
  if (!wasmBytes) {
    t.skip(
      'WASM module not built (nativeview_query.wasm); run cargo xtask module build query --target wasm32-unknown-unknown',
    );
    return;
  }

  const { baseUrl, close } = await startRpcServer();
  let mod: LoadedQueryModule | undefined;
  const ac1 = new AbortController();
  const ac2 = new AbortController();
  let pump1: Promise<void> | undefined;
  let pump2: Promise<void> | undefined;

  try {
    const router = new nv.WasmServiceRouter();
    mod = await loadQueryWasm(wasmBytes, router);
    const client = QueryClient.fromTransport(router);

    const h = client.createClient({
      baseUrl,
      rpcPrefix: '/rpc',
      defaultStaleTimeMs: 60_000n,
      defaultGcTimeMs: 300_000n,
      bearerToken: 'ts-token',
      allowLoopback: true,
      timeoutMs: 5_000,
    });
    assert.equal(client.liveClientCount(), 1);

    const ev1: QuerySlotsChangedEvent[] = [];
    const ev2: QuerySlotsChangedEvent[] = [];

    pump1 = (async () => {
      for await (const ev of client.slotsChanged(ac1.signal)) ev1.push(ev);
    })();
    pump2 = (async () => {
      for await (const ev of client.slotsChanged(ac2.signal)) ev2.push(ev);
    })();
    await Promise.resolve();

    const slot = client.subscribe(h, 'app.v1.Users/Get', enc.encode('id=1'), ['users'], {
      staleTimeMs: 60_000n,
      gcTimeMs: 300_000n,
      retryCount: 0,
      refetchOnFocus: true,
      refetchOnReconnect: true,
    });
    assert.equal(client.liveSlotCount(h), 1);
    assert.equal(client.read(h, slot).state, QueryEntryState.Pending);

    // 1. Live async fetch against local HTTP RPC server
    const fetched = await client.fetch(h, slot);
    assert.equal(fetched.state, QueryEntryState.Fresh);
    assert.equal(dec.decode(fetched.dataBytes!), 'user:alice-ts');
    assert.equal(client.isStale(h, slot), false);

    // 2. Live async runAction returning Nv-Invalidate: users
    const actionOut = await client.runAction(h, 'app.v1.Users/UpdateUser', enc.encode('patch'));
    assert.equal(dec.decode(actionOut), 'updated-ts');
    assert.equal(client.isStale(h, slot), true);
    assert.ok(client.onFocus(h).includes(slot));
    assert.ok(client.onReconnect(h).includes(slot));

    // 3. Dehydrate & hydrate NV0Q v2 into a second client
    const nv0q = client.dehydrate(h);
    assert.equal(dec.decode(nv0q.subarray(0, 4)), 'NV0Q');
    const h2 = client.createClient({
      baseUrl,
      rpcPrefix: '/rpc',
      defaultStaleTimeMs: 60_000n,
      defaultGcTimeMs: 300_000n,
      bearerToken: null,
      allowLoopback: true,
      timeoutMs: 5_000,
    });
    assert.equal(client.hydrate(h2, nv0q), 1);
    const slot2 = client.subscribe(h2, 'app.v1.Users/Get', enc.encode('id=1'), [], {
      staleTimeMs: 60_000n,
      gcTimeMs: 300_000n,
      retryCount: 0,
      refetchOnFocus: false,
      refetchOnReconnect: false,
    });
    assert.equal(dec.decode(client.read(h2, slot2).dataBytes!), 'user:alice-ts');

    // 4. Cooperative AbortSignal cancellation
    const slowSlot = client.subscribe(h, 'app.v1.Users/SlowProc', enc.encode('slow'), [], {
      staleTimeMs: 60_000n,
      gcTimeMs: 300_000n,
      retryCount: 0,
      refetchOnFocus: false,
      refetchOnReconnect: false,
    });
    const cancelAc = new AbortController();
    const slowPromise = client.fetch(h, slowSlot, { signal: cancelAc.signal });
    setTimeout(() => cancelAc.abort(), 30);
    await assert.rejects(slowPromise);

    // 5. Event fan-out, unsubscribe, and 100-update stress burst
    await new Promise((r) => setTimeout(r, 15));
    assert.ok(ev1.length > 0 && ev2.length > 0, 'both subscribers must receive slotsChanged');
    const count2Before = ev2.length;
    ac2.abort();
    await pump2;

    for (let i = 0; i < 100; i++) {
      client.setQueryData(h, 'app.v1.Users/Get', enc.encode('id=1'), enc.encode(`v-${i}`));
    }
    await new Promise((r) => setTimeout(r, 20));
    assert.ok(ev1.length >= count2Before + 100, 'active subscriber must receive all 100 updates');
    assert.equal(ev2.length, count2Before, 'unsubscribed listener must receive zero further events');

    ac1.abort();
    await pump1;

    // 6. Router dispatch for adjustSlotEnabled, unsubscribeWithEnabled, and clear
    client.adjustSlotEnabled(h, slot, true, false);
    assert.equal(client.onFocus(h).includes(slot), false);
    client.adjustSlotEnabled(h, slot, false, true);
    client.clear(h);
    assert.equal(client.read(h, slot).state, QueryEntryState.Pending);
    assert.equal(client.read(h, slot).dataBytes, null);

    // 7. RAII handle close + double close
    client.unsubscribeWithEnabled(h, slot, true);
    client.destroyClient(h2);
    client.destroyClient(h);
    assert.equal(client.liveClientCount(), 0);
    assert.throws(() => client.liveSlotCount(h));
  } finally {
    ac1.abort();
    ac2.abort();
    await Promise.allSettled([pump1, pump2]);
    mod?.dispose();
    await close();
  }
});

test('WasmServiceRouter dispatches clear, unsubscribeWithEnabled, and adjustSlotEnabled cleanly', () => {
  const calls: string[] = [];
  const fakeBackend = {
    createClient() {
      return new QueryClientHandle(7n);
    },
    destroyClient() {},
    liveClientCount() {
      return 1;
    },
    subscribe() {
      return 42n;
    },
    unsubscribe() {},
    unsubscribeWithEnabled(client: QueryClientHandle, slotHandle: bigint, wasEnabled: boolean) {
      calls.push(`unsubscribeWithEnabled:${client.requireRawValue()}:${slotHandle}:${wasEnabled}`);
    },
    adjustSlotEnabled(
      client: QueryClientHandle,
      slotHandle: bigint,
      wasEnabled: boolean,
      nowEnabled: boolean,
    ) {
      calls.push(
        `adjustSlotEnabled:${client.requireRawValue()}:${slotHandle}:${wasEnabled}->${nowEnabled}`,
      );
    },
    read() {
      return {
        state: QueryEntryState.Pending,
        dataBytes: null,
        errorKind: null,
        errorBytes: null,
        updatedAtMs: 0n,
        isFetching: false,
      };
    },
    isStale() {
      return true;
    },
    liveSlotCount() {
      return 0;
    },
    async fetch() {
      throw new Error('unused');
    },
    async runAction() {
      throw new Error('unused');
    },
    setQueryData() {},
    invalidateTag() {
      return 0;
    },
    invalidateAll() {
      return 0;
    },
    clear(client: QueryClientHandle) {
      calls.push(`clear:${client.requireRawValue()}`);
    },
    dehydrate() {
      return new Uint8Array(0);
    },
    hydrate() {
      return 0;
    },
    onFocus() {
      return [];
    },
    onReconnect() {
      return [];
    },
    dispose() {},
  };

  const router = new nv.WasmServiceRouter();
  const unreg = registerQueryRouter(fakeBackend, router);
  try {
    const client = QueryClient.fromTransport(router);
    const h = new QueryClientHandle(7n);
    client.adjustSlotEnabled(h, 42n, false, true);
    client.adjustSlotEnabled(h, 42n, true, false);
    client.clear(h);
    client.unsubscribeWithEnabled(h, 42n, false);
    client.unsubscribeWithEnabled(h, 99n, true);

    assert.deepEqual(calls, [
      'adjustSlotEnabled:7:42:false->true',
      'adjustSlotEnabled:7:42:true->false',
      'clear:7',
      'unsubscribeWithEnabled:7:42:false',
      'unsubscribeWithEnabled:7:99:true',
    ]);
  } finally {
    unreg();
  }
});
