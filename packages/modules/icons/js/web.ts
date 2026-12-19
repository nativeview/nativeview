import * as _nv from '@nativeview/host';
import {
  IconRegistryHandle,
  IconsClient,
  IconsMethods,
  decodeIconPackBuildInputWire,
  decodeMemoryPressureWire,
  encodeIconIdPartsWire,
  encodeIconPackInfoWire,
  encodeResolvedIconDataWire,
  type IconsDirectWasmExports,
} from './icons_hybrid.generated.ts';

export * from './icons_hybrid.generated.ts';

export interface LoadedIconsModule {
  readonly client: IconsClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_icons.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `IconsClient.SERVICE_ID` on a shared
 * `WasmServiceRouter` so `IconsClient.fromTransport(router)` and `IconsClient.fromWasm(...)`
 * both share the same WASM instance without duplicating runtime or codec code.
 */
export async function loadIconsWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedIconsModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as IconsDirectWasmExports;
  const client = IconsClient.fromWasm(exports, host);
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
    unregister = router.register(IconsClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case IconsMethods.createRegistry: {
            if (request.byteLength !== 0) {
              throw new _nv.DirectError(_nv.ModStatus.Codec, 'expected empty request');
            }
            const h = client.createRegistry();
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case IconsMethods.destroyRegistry: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            client.destroyRegistry(new IconRegistryHandle(raw));
            return new Uint8Array(0);
          }
          case IconsMethods.mountPack: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const bytes = r.readBytes();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const info = client.mountPack(new IconRegistryHandle(raw), bytes);
            const w = new _nv.WireWriter();
            encodeIconPackInfoWire(w, info);
            return w.toBytes();
          }
          case IconsMethods.unmountPack: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const prefix = r.readStr();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const removed = client.unmountPack(new IconRegistryHandle(raw), prefix);
            const w = new _nv.WireWriter();
            w.putBool(removed);
            return w.toBytes();
          }
          case IconsMethods.inspectPack: {
            const info = client.inspectPack(request);
            const w = new _nv.WireWriter();
            encodeIconPackInfoWire(w, info);
            return w.toBytes();
          }
          case IconsMethods.listPackNames: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const prefix = r.readStr();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const names = client.listPackNames(new IconRegistryHandle(raw), prefix);
            const w = new _nv.WireWriter();
            w.putU32(names.length);
            for (const n of names) w.putStr(n);
            return w.toBytes();
          }
          case IconsMethods.resolve: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const fullId = r.readStr();
            const width = r.readF32();
            const height = r.readF32();
            const tintRgba = r.readBool() ? r.readU32() : null;
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const out = client.resolve(new IconRegistryHandle(raw), fullId, width, height, tintRgba);
            const w = new _nv.WireWriter();
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              encodeResolvedIconDataWire(w, out);
            }
            return w.toBytes();
          }
          case IconsMethods.suggest: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const prefix = r.readStr();
            const query = r.readStr();
            const limit = r.readU32();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const out = client.suggest(new IconRegistryHandle(raw), prefix, query, limit);
            const w = new _nv.WireWriter();
            w.putU32(out.length);
            for (const s of out) w.putStr(s);
            return w.toBytes();
          }
          case IconsMethods.buildPack: {
            const r = new _nv.WireReader(request);
            const input = decodeIconPackBuildInputWire(r);
            r.requireEnd();
            return client.buildPack(input);
          }
          case IconsMethods.isDirectionalName: {
            const name = _nv.decodeUtf8Strict(request);
            const out = client.isDirectionalName(name);
            const w = new _nv.WireWriter();
            w.putBool(out);
            return w.toBytes();
          }
          case IconsMethods.splitId: {
            const fullId = _nv.decodeUtf8Strict(request);
            const out = client.splitId(fullId);
            const w = new _nv.WireWriter();
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              encodeIconIdPartsWire(w, out);
            }
            return w.toBytes();
          }
          case IconsMethods.trimMemory: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const level = decodeMemoryPressureWire(r);
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const evicted = client.trimMemory(new IconRegistryHandle(raw), level);
            const w = new _nv.WireWriter();
            w.putU32(evicted);
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown icons method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
