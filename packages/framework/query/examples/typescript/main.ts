import * as nv from '@nativeview/host';
import {
  QueryClient,
  QueryEntryState,
  loadQueryWasm,
  tryResolveQueryWasmBytes,
} from '../../js/index.ts';

async function main(): Promise<void> {
  const wasmBytes = await tryResolveQueryWasmBytes();
  if (!wasmBytes) {
    return;
  }
  const router = new nv.WasmServiceRouter();
  const mod = await loadQueryWasm(wasmBytes, router);

  try {
    // #region quickstart
    const query = QueryClient.fromTransport(router);
    const enc = new TextEncoder();

    const client = query.createClient({
      baseUrl: 'https://api.example.com',
      rpcPrefix: '/rpc',
      defaultStaleTimeMs: 60_000n,
      defaultGcTimeMs: 300_000n,
      bearerToken: null,
      allowLoopback: false,
      timeoutMs: 10_000,
    });

    const slot = query.subscribe(client, 'app.v1.Users/Get', enc.encode('id=42'), ['users'], {
      staleTimeMs: 60_000n,
      gcTimeMs: 300_000n,
      retryCount: 0,
      refetchOnFocus: true,
      refetchOnReconnect: true,
    });
    query.setQueryData(client, 'app.v1.Users/Get', enc.encode('id=42'), enc.encode('alice'));

    const snap = query.read(client, slot);
    const invalidated = query.invalidateTag(client, 'users');
    const snapshotBytes = query.dehydrate(client);
    query.destroyClient(client);
    // #endregion quickstart

    if (
      snap.state !== QueryEntryState.Fresh ||
      invalidated !== 1 ||
      new TextDecoder().decode(snapshotBytes.subarray(0, 4)) !== 'NV0Q'
    ) {
      throw new Error('Unexpected query example state');
    }
    console.log('TypeScript QueryClient example passed');
  } finally {
    mod.dispose();
  }
}

await main();
