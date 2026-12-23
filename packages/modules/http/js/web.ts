import * as _nv from '@nativeview/host';
import {
  HttpClient,
  HttpMethod,
  HttpMethods,
  HttpProtocol,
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
  [HttpMethod.Options]: 'OPTIONS',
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
  router: _nv.WasmServiceRouter | null = _nv.getDefaultWasmRouter(),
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
              protocol: HttpProtocol.Unknown,
              metrics: null,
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

interface NodeFsLike {
  existsSync?(path: string | URL): boolean;
  readFileSync?(path: string | URL): Uint8Array;
}

interface NodeProcessLike {
  env?: Record<string, string | undefined>;
  getBuiltinModule?(id: string): NodeFsLike | undefined;
}

let _lazyHttpSource: _nv.WasmModuleSource | null = null;
let _lazyHttpLoad: Promise<LoadedHttpModule> | null = null;

/** Overrides the default WASM source used for lazy auto-loading by `new HttpClient()`. */
export function setDefaultHttpWasmSource(source: _nv.WasmModuleSource): void {
  _lazyHttpSource = source;
  _lazyHttpLoad = null;
}

function resolveDefaultHttpWasmSource(): _nv.WasmModuleSource | null {
  if (_lazyHttpSource) return _lazyHttpSource;
  const proc = (globalThis as { process?: NodeProcessLike }).process;
  const fs = proc?.getBuiltinModule?.('node:fs');
  if (fs?.readFileSync) {
    const candidates: Array<string | URL> = [];
    const envPath = proc?.env?.NV_HTTP_WASM;
    if (envPath) candidates.push(envPath);
    candidates.push(new URL('../wasm/nativeview_http.wasm', import.meta.url));
    candidates.push(new URL('../../wasm/nativeview_http.wasm', import.meta.url));
    for (const candidate of candidates) {
      try {
        if (fs.existsSync && !fs.existsSync(candidate)) continue;
        return fs.readFileSync(candidate);
      } catch {
        // Try next candidate path.
      }
    }
    return null;
  }
  if (typeof fetch === 'function') {
    return fetch(new URL('../wasm/nativeview_http.wasm', import.meta.url));
  }
  return null;
}

function ensureLazyHttpRegistered(): void {
  if (
    _nv.tryAutoLoadNativeModule('nativeview_http', {
      envVar: 'NV_HTTP_LIB',
      moduleUrl: import.meta.url,
      reregisterSymbol: 'nv_mod_http_reregister_runtime',
      unregisterSymbol: 'nv_mod_http_unregister_runtime',
    })
  ) {
    return;
  }
  const router = _nv.getDefaultWasmRouter();
  if (router.has(HttpClient.SERVICE_ID)) return;
  router.register(HttpClient.SERVICE_ID, {
    async invokeAsync(
      methodId: number,
      request: Uint8Array,
      options?: _nv.DirectCallOptions,
    ): Promise<Uint8Array> {
      if (methodId !== HttpMethods.send) {
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown http method ${methodId}`);
      }
      if (!_lazyHttpLoad) {
        const source = resolveDefaultHttpWasmSource();
        if (!source) {
          throw new _nv.DirectError(
            _nv.ModStatus.Unsupported,
            'Http is not available: nativeview_http.wasm could not be located (set NV_HTTP_WASM or call loadHttpWasm).',
          );
        }
        _lazyHttpLoad = loadHttpWasm(source, router).catch((err) => {
          _lazyHttpLoad = null;
          throw err;
        });
      }
      const loaded = await _lazyHttpLoad;
      const r = new _nv.WireReader(request);
      const req = decodeHttpRequestWire(r);
      r.requireEnd();
      const resp = await loaded.client.send(req, options);
      const w = new _nv.WireWriter();
      encodeHttpResponseWire(w, resp);
      return w.toBytes();
    },
  });
}

_nv.NvServiceRegistry.registerDefaultModuleLoader(
  HttpClient.SERVICE_ID,
  ensureLazyHttpRegistered,
);
