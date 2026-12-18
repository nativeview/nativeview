import * as _nv from '@nativeview/host';
import {
  StorageClient,
  StorageMethods,
  type StorageDirectWasmExports,
} from '../web/ts/storage_hybrid.generated.ts';

export * from '../web/ts/storage_hybrid.generated.ts';

export interface LoadedStorageModule {
  readonly client: StorageClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_storage.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `StorageClient.SERVICE_ID` on a shared
 * `WasmServiceRouter` so `StorageClient.fromTransport(router)` and `StorageClient.fromWasm(...)`
 * both share the same WASM instance without duplicating runtime or codec code.
 */
export async function loadStorageWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedStorageModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as StorageDirectWasmExports;
  const client = StorageClient.fromWasm(exports, host);
  let unregister: (() => void) | null = null;
  let disposed = false;

  const dispose = (): void => {
    if (disposed) return;
    disposed = true;
    const unreg = unregister;
    unregister = null;
    if (unreg) {
      unreg();
    } else {
      client.dispose();
    }
  };

  if (router) {
    unregister = router.register(StorageClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        const r = new _nv.WireReader(request);
        const ns = r.readStr();
        const key = r.readBytes();
        if (methodId === StorageMethods.get) {
          r.requireEnd();
          const val = client.get(ns, key);
          return _nv.encodeOptRawBytes(val);
        }
        if (methodId === StorageMethods.put) {
          const val = r.readBytes();
          r.requireEnd();
          client.put(ns, key, val);
          return new Uint8Array(0);
        }
        if (methodId === StorageMethods.delete) {
          r.requireEnd();
          const removed = client.delete(ns, key);
          const w = new _nv.WireWriter();
          w.putBool(removed);
          return w.toBytes();
        }
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown storage method ${methodId}`);
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
