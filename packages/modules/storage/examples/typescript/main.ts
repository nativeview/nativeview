import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  StorageClient,
  StorageMethods,
} from '../../js/index.ts';

/**
 * Minimal wire `NvServiceTransport` for standalone execution.
 * In web/WASM apps, pass `StorageClient.fromWasm(exports, host)`.
 */
class LocalStorageTransport implements NvServiceTransport {
  private readonly store = new Map<string, Map<string, Uint8Array>>();

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== StorageClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const r = new _nv.WireReader(request);
    const ns = r.readStr();
    const keyHex = Array.from(r.readBytes(), (b) => b.toString(16).padStart(2, '0')).join('');
    if (methodId === StorageMethods.get) {
      r.requireEnd();
      const val = this.store.get(ns)?.get(keyHex);
      if (!val) return new Uint8Array([0]);
      const out = new Uint8Array(1 + val.byteLength);
      out[0] = 1;
      out.set(val, 1);
      return out;
    }
    if (methodId === StorageMethods.put) {
      const val = r.readBytes();
      r.requireEnd();
      let bucket = this.store.get(ns);
      if (!bucket) {
        bucket = new Map();
        this.store.set(ns, bucket);
      }
      bucket.set(keyHex, val.slice());
      return new Uint8Array(0);
    }
    if (methodId === StorageMethods.delete) {
      r.requireEnd();
      const removed = this.store.get(ns)?.delete(keyHex) ?? false;
      const w = new _nv.WireWriter();
      w.putBool(removed);
      return w.toBytes();
    }
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function main(): void {
  _nv.NvServiceRegistry.setDefaultTransport(new LocalStorageTransport());
  // #region quickstart
  const storage = new StorageClient();

  const key = new TextEncoder().encode('session:theme');
  const value = new TextEncoder().encode('dark');

  storage.put('prefs', key, value);
  const loaded = storage.get('prefs', key);

  const deleted = storage.delete('prefs', key);
  const afterDelete = storage.get('prefs', key);
  // #endregion quickstart

  if (!loaded || _nv.decodeUtf8Strict(loaded) !== 'dark') {
    throw new Error('expected round-tripped storage value');
  }
  if (!deleted) {
    throw new Error('expected key to be deleted');
  }
  if (afterDelete !== null) {
    throw new Error('expected deleted key to return null');
  }
  console.log(`TypeScript StorageClient example passed: ${_nv.decodeUtf8Strict(loaded)}`);
}

main();
