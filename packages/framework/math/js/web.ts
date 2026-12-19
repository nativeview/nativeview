import * as _nv from '@nativeview/host';
import {
  MathClient,
  MathMethods,
  decodeMathSvgConfigWire,
  encodeMathDiagnosticWire,
  encodeRenderedMathSvgWire,
  type MathDirectWasmExports,
} from './math_hybrid.generated.ts';

export * from './math_hybrid.generated.ts';

export interface LoadedMathModule {
  readonly client: MathClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_math.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `MathClient.SERVICE_ID` on a shared
 * `WasmServiceRouter` so `MathClient.fromTransport(router)` and `MathClient.fromWasm(...)`
 * both share the same WASM instance without duplicating runtime or codec code.
 */
export async function loadMathWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedMathModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as MathDirectWasmExports;
  const client = MathClient.fromWasm(exports, host);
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
    unregister = router.register(MathClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case MathMethods.texToSvg: {
            const r = new _nv.WireReader(request);
            const tex = r.readStr();
            const config = decodeMathSvgConfigWire(r);
            r.requireEnd();
            const out = client.texToSvg(tex, config);
            const w = new _nv.WireWriter();
            encodeRenderedMathSvgWire(w, out);
            return w.toBytes();
          }
          case MathMethods.texToSpokenText: {
            const tex = _nv.decodeUtf8Strict(request);
            const out = client.texToSpokenText(tex);
            return new TextEncoder().encode(out);
          }
          case MathMethods.validateTex: {
            const tex = _nv.decodeUtf8Strict(request);
            const out = client.validateTex(tex);
            const w = new _nv.WireWriter();
            w.putLen(out.length);
            for (const diag of out) {
              encodeMathDiagnosticWire(w, diag);
            }
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown math method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
