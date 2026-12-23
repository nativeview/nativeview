import * as _nv from '@nativeview/host';
import {
  LottieClient,
  LottieMethods,
  encodeLottieAssetInfoWire,
  type LottieDirectWasmExports,
} from '../web/ts/lottie_hybrid.generated.ts';

export * from '../web/ts/lottie_hybrid.generated.ts';
export * from '../ts/nv_lottie_tables.generated.ts';
export * from '../web/ts/nv_lottie_policy.generated.ts';
export * from '../web/ts/nv_lottie_format_policy.generated.ts';

export interface LoadedLottieModule {
  readonly client: LottieClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Instantiates the standalone `nativeview_lottie.wasm` Direct-FFI module and returns a ready
 * `LottieClient` (optionally registering it on `router` so `LottieClient.fromTransport(router)`
 * dispatches directly to it).
 */
export async function loadLottieWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedLottieModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as LottieDirectWasmExports;
  const client = LottieClient.fromWasm(exports, host);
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
    unregister = router.register(LottieClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case LottieMethods.parseJson: {
            const json = _nv.decodeUtf8Strict(request);
            return client.parseJson(json);
          }
          case LottieMethods.parseJsonBytes: {
            return client.parseJsonBytes(request);
          }
          case LottieMethods.inspectAsset: {
            const info = client.inspectAsset(request);
            const w = new _nv.WireWriter();
            encodeLottieAssetInfoWire(w, info);
            return w.toBytes();
          }
          case LottieMethods.validateAsset: {
            const valid = client.validateAsset(request);
            const w = new _nv.WireWriter();
            w.putBool(valid);
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(
              _nv.ModStatus.Unsupported,
              `unknown lottie method ${methodId}`,
            );
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}

_nv.NvServiceRegistry.registerDefaultModuleLoader(LottieClient.SERVICE_ID, () => {
  _nv.tryAutoLoadNativeModule('nativeview_lottie', {
    envVar: 'NV_LOTTIE_DYLIB',
    moduleUrl: import.meta.url,
    reregisterSymbol: 'nv_mod_lottie_reregister_runtime',
    unregisterSymbol: 'nv_mod_lottie_unregister_runtime',
  });
});
