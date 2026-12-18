import * as _nv from '@nativeview/host';
import {
  HttpClient,
  HttpMethod,
  HttpMethods,
  decodeHttpRequestWire,
  encodeHttpResponseWire,
  type HttpDirectWasmExports,
  type HttpHeader,
} from '../web/ts/http_hybrid.generated.ts';

export * from '../web/ts/http_hybrid.generated.ts';

interface HttpWasmExportsWithComplete extends HttpDirectWasmExports {
  nv_http_wasm_complete(requestId: bigint, status: number, respPtr: number, respLen: number): void;
}

const HTTP_METHOD_NAMES: Record<number, string> = {
  [HttpMethod.Get]: 'GET',
  [HttpMethod.Post]: 'POST',
  [HttpMethod.Put]: 'PUT',
  [HttpMethod.Patch]: 'PATCH',
  [HttpMethod.Delete]: 'DELETE',
  [HttpMethod.Head]: 'HEAD',
};

export interface LoadedHttpModule {
  readonly client: HttpClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_http.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` + Web `fetch` import bridge, and optionally registers `HttpClient.SERVICE_ID`
 * on a shared `WasmServiceRouter` so `HttpClient.fromTransport(router)` and `HttpClient.fromWasm(...)`
 * share the same WASM instance without duplicating runtime or codec code.
 */
export async function loadHttpWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
  fetchImpl: typeof fetch = globalThis.fetch.bind(globalThis),
): Promise<LoadedHttpModule> {
  const host = new _nv.DirectWasmHost();
  const controllers = new Map<bigint, AbortController>();
  let wasmExports!: HttpWasmExportsWithComplete;

  const instance = await _nv.instantiateWasmModule(source, {
    ...host.imports(),
    nv_http_fetch: {
      start_fetch(requestId: bigint, reqPtr: number, reqLen: number): number {
        const reqBytes = new Uint8Array(wasmExports.memory.buffer, reqPtr >>> 0, reqLen >>> 0).slice();
        const r = new _nv.WireReader(reqBytes);
        const req = decodeHttpRequestWire(r);
        r.requireEnd();

        const ac = new AbortController();
        controllers.set(requestId, ac);
        const method = HTTP_METHOD_NAMES[req.method] ?? 'GET';
        const body =
          req.method === HttpMethod.Get || req.method === HttpMethod.Head || req.body.length === 0
            ? undefined
            : req.body.slice();

        void (async () => {
          try {
            const res = await fetchImpl(req.url, {
              method,
              headers: req.headers.map((h) => [h.name, h.value] as [string, string]),
              body,
              signal: ac.signal,
            });
            const respHeaders: HttpHeader[] = [];
            res.headers.forEach((value, name) => respHeaders.push({ name, value }));
            const respBody = new Uint8Array(await res.arrayBuffer());
            const w = new _nv.WireWriter();
            encodeHttpResponseWire(w, {
              status: res.status,
              headers: respHeaders,
              body: respBody,
              finalUrl: res.url || req.url,
            });
            const encoded = w.toBytes();
            const ptr = wasmExports.nv_hybrid_alloc(encoded.byteLength);
            try {
              new Uint8Array(wasmExports.memory.buffer, ptr >>> 0, encoded.byteLength).set(encoded);
              wasmExports.nv_http_wasm_complete(requestId, 0, ptr, encoded.byteLength);
            } finally {
              wasmExports.nv_hybrid_free(ptr, encoded.byteLength);
            }
          } catch {
            const code = ac.signal.aborted ? _nv.ModStatus.Cancelled : _nv.ModStatus.IoError;
            wasmExports.nv_http_wasm_complete(requestId, code, 0, 0);
          } finally {
            controllers.delete(requestId);
          }
        })();
        return 0;
      },
      cancel_fetch(requestId: bigint): void {
        controllers.get(requestId)?.abort();
        controllers.delete(requestId);
      },
    },
  });

  wasmExports = instance.exports as unknown as HttpWasmExportsWithComplete;
  const client = HttpClient.fromWasm(wasmExports, host);
  let unregister: (() => void) | null = null;
  let disposed = false;

  const dispose = (): void => {
    if (disposed) return;
    disposed = true;
    for (const ac of controllers.values()) ac.abort();
    controllers.clear();
    const unreg = unregister;
    unregister = null;
    if (unreg) {
      unreg();
    } else {
      client.dispose();
    }
  };

  if (router) {
    unregister = router.register(HttpClient.SERVICE_ID, {
      async invokeAsync(
        methodId: number,
        request: Uint8Array,
        options?: _nv.DirectCallOptions,
      ): Promise<Uint8Array> {
        if (methodId !== HttpMethods.send) {
          throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown http method ${methodId}`);
        }
        const r = new _nv.WireReader(request);
        const req = decodeHttpRequestWire(r);
        r.requireEnd();
        const resp = await client.send(req, options);
        const w = new _nv.WireWriter();
        encodeHttpResponseWire(w, resp);
        return w.toBytes();
      },
      dispose() {
        for (const ac of controllers.values()) ac.abort();
        controllers.clear();
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
