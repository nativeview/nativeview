import * as _nv from '@nativeview/host';
import {
  SvgClient,
  SvgMethods,
  encodeSvgPictureInfoWire,
  type SvgDirectWasmExports,
} from '../web/ts/svg_hybrid.generated.ts';

export * from '../web/ts/svg_hybrid.generated.ts';

export interface LoadedSvgModule {
  readonly client: SvgClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Instantiates the standalone `nativeview_svg.wasm` Direct-FFI module and returns a ready
 * `SvgClient` (optionally registering it on `router` so `SvgClient.fromTransport(router)`
 * dispatches directly to it).
 */
export async function loadSvgWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedSvgModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as SvgDirectWasmExports;
  const client = SvgClient.fromWasm(exports, host);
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
    unregister = router.register(SvgClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case SvgMethods.parseMarkup: {
            const markup = _nv.decodeUtf8Strict(request);
            return client.parseMarkup(markup);
          }
          case SvgMethods.parseMarkupBytes: {
            return client.parseMarkupBytes(request);
          }
          case SvgMethods.inspectPicture: {
            const info = client.inspectPicture(request);
            const w = new _nv.WireWriter();
            encodeSvgPictureInfoWire(w, info);
            return w.toBytes();
          }
          case SvgMethods.validatePicture: {
            const valid = client.validatePicture(request);
            const w = new _nv.WireWriter();
            w.putBool(valid);
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(
              _nv.ModStatus.Unsupported,
              `unknown svg method ${methodId}`,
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

_nv.NvServiceRegistry.registerDefaultModuleLoader(SvgClient.SERVICE_ID, () => {
  _nv.tryAutoLoadNativeModule('nativeview_svg', {
    envVar: 'NV_SVG_DYLIB',
    moduleUrl: import.meta.url,
    reregisterSymbol: 'nv_mod_svg_reregister_runtime',
    unregisterSymbol: 'nv_mod_svg_unregister_runtime',
  });
});
