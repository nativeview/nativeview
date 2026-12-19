import * as _nv from '@nativeview/host';
import {
  AssetSourceHandle,
  AssetsClient,
  AssetsMethods,
  decodeAssetSourceConfigWire,
  encodeAssetManifestEntryWire,
  encodeAssetManifestSummaryWire,
  encodeAssetPayloadWire,
  type AssetsDirectWasmExports,
} from './assets_hybrid.generated.ts';

export * from './assets_hybrid.generated.ts';

export interface LoadedAssetsModule {
  readonly client: AssetsClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_assets.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `AssetsClient.SERVICE_ID` on a shared
 * `WasmServiceRouter`.
 */
export async function loadAssetsWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedAssetsModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as AssetsDirectWasmExports;
  const client = AssetsClient.fromWasm(exports, host);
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
    unregister = router.register(AssetsClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case AssetsMethods.openSource: {
            const r = new _nv.WireReader(request);
            const cfg = decodeAssetSourceConfigWire(r);
            r.requireEnd();
            const h = client.openSource(cfg);
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case AssetsMethods.closeSource: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            client.closeSource(new AssetSourceHandle(raw));
            return new Uint8Array(0);
          }
          case AssetsMethods.load: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const uri = r.readStr();
            const maxBytes = r.readU32();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const out = client.load(new AssetSourceHandle(raw), uri, maxBytes);
            const w = new _nv.WireWriter();
            encodeAssetPayloadWire(w, out);
            return w.toBytes();
          }
          case AssetsMethods.decodeManifest: {
            const out = client.decodeManifest(request);
            const w = new _nv.WireWriter();
            encodeAssetManifestSummaryWire(w, out);
            return w.toBytes();
          }
          case AssetsMethods.lookupManifest: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const relPath = r.readStr();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const out = client.lookupManifest(new AssetSourceHandle(raw), relPath);
            const w = new _nv.WireWriter();
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              encodeAssetManifestEntryWire(w, out);
            }
            return w.toBytes();
          }
          case AssetsMethods.remoteUrlFor: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const relPath = r.readStr();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const out = client.remoteUrlFor(new AssetSourceHandle(raw), relPath);
            if (out === null) return new Uint8Array([0]);
            const utf8 = _nv.encodeUtf8Strict(out);
            const framed = new Uint8Array(1 + utf8.byteLength);
            framed[0] = 1;
            framed.set(utf8, 1);
            return framed;
          }
          case AssetsMethods.assetWebUrl: {
            const r = new _nv.WireReader(request);
            const uri = r.readStr();
            const base = r.readBool() ? r.readStr() : null;
            r.requireEnd();
            const out = client.assetWebUrl(uri, base);
            if (out === null) return new Uint8Array([0]);
            const utf8 = _nv.encodeUtf8Strict(out);
            const framed = new Uint8Array(1 + utf8.byteLength);
            framed[0] = 1;
            framed.set(utf8, 1);
            return framed;
          }
          case AssetsMethods.validateRelPath: {
            const relPath = _nv.decodeUtf8Strict(request);
            client.validateRelPath(relPath);
            return new Uint8Array(0);
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown assets method ${methodId}`);
        }
      },
      async invokeAsync(
        methodId: number,
        request: Uint8Array,
        options?: _nv.DirectCallOptions,
      ): Promise<Uint8Array> {
        switch (methodId) {
          case AssetsMethods.loadAsync: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const uri = r.readStr();
            const maxBytes = r.readU32();
            r.requireEnd();
            if (raw === 0n) throw new _nv.DirectError(_nv.ModStatus.NullHandle, 'zero handle');
            const out = await client.loadAsync(new AssetSourceHandle(raw), uri, maxBytes, options);
            const w = new _nv.WireWriter();
            encodeAssetPayloadWire(w, out);
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown async assets method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
