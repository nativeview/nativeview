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

interface NodeFsLike {
  existsSync?(path: string | URL): boolean;
  readFileSync?(path: string | URL): Uint8Array;
}

interface NodeProcessLike {
  env?: Record<string, string | undefined>;
  getBuiltinModule?(id: string): NodeFsLike | undefined;
}

function registerStorageOnRouter(
  client: StorageClient,
  router: _nv.WasmServiceRouter,
): () => void {
  return router.register(StorageClient.SERVICE_ID, {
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

function wrapLoadedStorage(
  exports: StorageDirectWasmExports,
  host: _nv.DirectWasmHost,
  router?: _nv.WasmServiceRouter,
): LoadedStorageModule {
  const client = StorageClient.fromWasm(exports, host);
  let unregister: (() => void) | null = router ? registerStorageOnRouter(client, router) : null;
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

  return { client, host, dispose };
}

/**
 * Loads the standalone `nativeview_storage.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and registers `StorageClient.SERVICE_ID` on `router` (defaulting to the
 * process-wide default `WasmServiceRouter` so `new StorageClient()` works without extra setup).
 */
export async function loadStorageWasm(
  source: _nv.WasmModuleSource,
  router: _nv.WasmServiceRouter | null = _nv.getDefaultWasmRouter(),
): Promise<LoadedStorageModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as StorageDirectWasmExports;
  return wrapLoadedStorage(exports, host, router ?? undefined);
}

/**
 * Synchronously instantiates `nativeview_storage.wasm` from in-memory bytes or a compiled
 * `WebAssembly.Module` and registers it on `router` (defaulting to `getDefaultWasmRouter()`).
 */
export function loadStorageWasmSync(
  source: Uint8Array | ArrayBuffer | WebAssembly.Module,
  router: _nv.WasmServiceRouter | null = _nv.getDefaultWasmRouter(),
): LoadedStorageModule {
  const host = new _nv.DirectWasmHost();
  const mod =
    source instanceof WebAssembly.Module
      ? source
      : new WebAssembly.Module(source instanceof ArrayBuffer ? source : (source.slice().buffer as ArrayBuffer));
  const instance = new WebAssembly.Instance(mod, host.imports());
  const exports = instance.exports as unknown as StorageDirectWasmExports;
  return wrapLoadedStorage(exports, host, router ?? undefined);
}

function tryAutoLoadStorageSync(): void {
  if (
    _nv.tryAutoLoadNativeModule('nativeview_storage', {
      envVar: 'NV_STORAGE_LIB',
      moduleUrl: import.meta.url,
      reregisterSymbol: 'nv_mod_storage_reregister_runtime',
      unregisterSymbol: 'nv_mod_storage_unregister_runtime',
    })
  ) {
    return;
  }
  const proc = (globalThis as { process?: NodeProcessLike }).process;
  const fs = proc?.getBuiltinModule?.('node:fs');
  if (!fs?.readFileSync) return;
  const candidates: Array<string | URL> = [];
  const envPath = proc?.env?.NV_STORAGE_WASM;
  if (envPath) candidates.push(envPath);
  const parentDir = new URL('../', import.meta.url);
  const pkgRootDir = new URL('../', parentDir);
  candidates.push(new URL('wasm/nativeview_storage.wasm', parentDir));
  candidates.push(new URL('wasm/nativeview_storage.wasm', pkgRootDir));
  for (const candidate of candidates) {
    try {
      if (fs.existsSync && !fs.existsSync(candidate)) continue;
      const bytes = fs.readFileSync(candidate);
      loadStorageWasmSync(bytes, _nv.getDefaultWasmRouter());
      return;
    } catch {
      // Try next candidate path.
    }
  }
}

_nv.NvServiceRegistry.registerDefaultModuleLoader(
  StorageClient.SERVICE_ID,
  tryAutoLoadStorageSync,
);
