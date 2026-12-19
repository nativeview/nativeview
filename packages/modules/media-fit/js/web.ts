import * as _nv from '@nativeview/host';
import {
  MediaFitClient,
  MediaFitMethods,
  decodeFramingWire,
  decodeImageSamplingWire,
  encodeImagePlacementWire,
  encodeMatrixSamplingFlagsWire,
  encodeScaledDimensionsWire,
  type MediaFitDirectWasmExports,
} from './media_fit_hybrid.generated.ts';

export * from './media_fit_hybrid.generated.ts';

export interface LoadedMediaFitModule {
  readonly client: MediaFitClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_media_fit.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `MediaFitClient.SERVICE_ID` on a shared
 * `WasmServiceRouter` so `MediaFitClient.fromTransport(router)` and `MediaFitClient.fromWasm(...)`
 * both share the same WASM instance without duplicating runtime or codec code.
 */
export async function loadMediaFitWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedMediaFitModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as MediaFitDirectWasmExports;
  const client = MediaFitClient.fromWasm(exports, host);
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
    unregister = router.register(MediaFitClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case MediaFitMethods.computePlacement: {
            const r = new _nv.WireReader(request);
            const dstX = r.readF32();
            const dstY = r.readF32();
            const dstW = r.readF32();
            const dstH = r.readF32();
            const imgW = r.readF32();
            const imgH = r.readF32();
            const framing = decodeFramingWire(r);
            r.requireEnd();
            const out = client.computePlacement(dstX, dstY, dstW, dstH, imgW, imgH, framing);
            const w = new _nv.WireWriter();
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              encodeImagePlacementWire(w, out);
            }
            return w.toBytes();
          }
          case MediaFitMethods.computePlacementScaled: {
            const r = new _nv.WireReader(request);
            const dstX = r.readF32();
            const dstY = r.readF32();
            const dstW = r.readF32();
            const dstH = r.readF32();
            const natW = r.readU32();
            const natH = r.readU32();
            const decW = r.readU32();
            const decH = r.readU32();
            const framing = decodeFramingWire(r);
            r.requireEnd();
            const out = client.computePlacementScaled(dstX, dstY, dstW, dstH, natW, natH, decW, decH, framing);
            const w = new _nv.WireWriter();
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              encodeImagePlacementWire(w, out);
            }
            return w.toBytes();
          }
          case MediaFitMethods.computeScaledDimensions: {
            const r = new _nv.WireReader(request);
            const natW = r.readU32();
            const natH = r.readU32();
            const maxEdge = r.readU32();
            r.requireEnd();
            const out = client.computeScaledDimensions(natW, natH, maxEdge);
            const w = new _nv.WireWriter();
            encodeScaledDimensionsWire(w, out);
            return w.toBytes();
          }
          case MediaFitMethods.resolveSamplingMode: {
            const r = new _nv.WireReader(request);
            const sampling = decodeImageSamplingWire(r);
            const isExact = r.readBool();
            const isMinifying = r.readBool();
            r.requireEnd();
            const out = client.resolveSamplingMode(sampling, isExact, isMinifying);
            const w = new _nv.WireWriter();
            w.putU32(out);
            return w.toBytes();
          }
          case MediaFitMethods.computeMatrixSamplingFlags: {
            const r = new _nv.WireReader(request);
            const m00 = r.readF32();
            const m10 = r.readF32();
            const m01 = r.readF32();
            const m11 = r.readF32();
            const m30 = r.readF32();
            const m31 = r.readF32();
            const m33 = r.readF32();
            const dstW = r.readF32();
            const dstH = r.readF32();
            const srcW = r.readF32();
            const srcH = r.readF32();
            const allowExact = r.readBool();
            r.requireEnd();
            const out = client.computeMatrixSamplingFlags(m00, m10, m01, m11, m30, m31, m33, dstW, dstH, srcW, srcH, allowExact);
            const w = new _nv.WireWriter();
            encodeMatrixSamplingFlagsWire(w, out);
            return w.toBytes();
          }
          case MediaFitMethods.parseImageFit: {
            const raw = _nv.decodeUtf8Strict(request);
            const out = client.parseImageFit(raw);
            const w = new _nv.WireWriter();
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              w.putU32(out);
            }
            return w.toBytes();
          }
          case MediaFitMethods.parseImageSampling: {
            const raw = _nv.decodeUtf8Strict(request);
            const out = client.parseImageSampling(raw);
            const w = new _nv.WireWriter();
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              w.putU32(out);
            }
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown media-fit method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}

_nv.NvServiceRegistry.registerDefaultModuleLoader(MediaFitClient.SERVICE_ID, () => {
  _nv.tryAutoLoadNativeModule('nativeview_media_fit', {
    envVar: 'NV_MEDIA_FIT_LIB',
    moduleUrl: import.meta.url,
    reregisterSymbol: 'nv_mod_media_fit_reregister_runtime',
    unregisterSymbol: 'nv_mod_media_fit_unregister_runtime',
  });
});
