import * as _nv from '@nativeview/host';
import {
  QueryClient,
  QueryClientHandle,
  QueryMethods,
  decodeQueryClientConfigWire,
  decodeQueryOptionsWire,
  encodeQuerySnapshotWire,
  type QueryDirectWasmExports,
} from './query_hybrid.generated.ts';

export * from './query_hybrid.generated.ts';

interface QueryWasmExportsWithComplete extends QueryDirectWasmExports {
  nv_query_wasm_complete(requestId: bigint, status: number, respPtr: number, respLen: number): void;
}

export interface LoadedQueryModule {
  readonly client: QueryClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_query.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and Web `fetch` bridge, and optionally registers `QueryClient.SERVICE_ID`
 * (sync methods, async `fetch`/`runAction`, and `slotsChanged` push events) on a shared
 * `WasmServiceRouter`.
 */
export async function loadQueryWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
  fetchImpl: typeof fetch = globalThis.fetch.bind(globalThis),
): Promise<LoadedQueryModule> {
  const host = new _nv.DirectWasmHost();
  const inFlight = new Map<
    bigint,
    { ac: AbortController; timer: ReturnType<typeof setTimeout> | undefined }
  >();
  let wasmExports!: QueryWasmExportsWithComplete;
  let disposed = false;

  const instance = await _nv.instantiateWasmModule(source, {
    ...host.imports(),
    nv_query_fetch: {
      start_fetch(requestId: bigint, reqPtr: number, reqLen: number): number {
        const reqBytes = new Uint8Array(wasmExports.memory.buffer, reqPtr >>> 0, reqLen >>> 0).slice();
        const r = new _nv.WireReader(reqBytes);
        const url = r.readStr();
        const hasBearer = r.readU8();
        const bearer = hasBearer === 1 ? r.readStr() : null;
        const body = r.readBytes();
        const timeoutMs = r.readU32();
        r.requireEnd();

        const ac = new AbortController();
        let timer: ReturnType<typeof setTimeout> | undefined;
        if (timeoutMs > 0) {
          timer = setTimeout(() => ac.abort(), timeoutMs);
        }
        inFlight.set(requestId, { ac, timer });

        const headers: [string, string][] = [
          ['Content-Type', 'application/cbor'],
          ['Accept', 'application/cbor'],
        ];
        if (bearer !== null && bearer.length > 0) {
          headers.push(['Authorization', `Bearer ${bearer}`]);
        }

        void (async () => {
          try {
            const res = await fetchImpl(url, {
              method: 'POST',
              headers,
              body: body.slice(),
              signal: ac.signal,
            });
            const respHeaders: [string, string][] = [];
            res.headers.forEach((value, name) => respHeaders.push([name, value]));
            const respBody = new Uint8Array(await res.arrayBuffer());
            if (disposed) return;
            const w = new _nv.WireWriter();
            w.putU16(res.status);
            w.putU32(respHeaders.length);
            for (const [k, v] of respHeaders) {
              w.putStr(k);
              w.putStr(v);
            }
            w.putBytes(respBody);
            const encoded = w.toBytes();
            const ptr = wasmExports.nv_hybrid_alloc(encoded.byteLength);
            try {
              new Uint8Array(wasmExports.memory.buffer, ptr >>> 0, encoded.byteLength).set(encoded);
              wasmExports.nv_query_wasm_complete(requestId, 0, ptr, encoded.byteLength);
            } finally {
              wasmExports.nv_hybrid_free(ptr, encoded.byteLength);
            }
          } catch {
            if (!disposed) {
              const code = ac.signal.aborted ? _nv.ModStatus.Cancelled : _nv.ModStatus.IoError;
              wasmExports.nv_query_wasm_complete(requestId, code, 0, 0);
            }
          } finally {
            if (timer !== undefined) clearTimeout(timer);
            inFlight.delete(requestId);
          }
        })();
        return 0;
      },
      cancel_fetch(requestId: bigint): void {
        const entry = inFlight.get(requestId);
        if (entry) {
          if (entry.timer !== undefined) clearTimeout(entry.timer);
          entry.ac.abort();
          inFlight.delete(requestId);
        }
      },
    },
  });

  wasmExports = instance.exports as unknown as QueryWasmExportsWithComplete;
  const client = QueryClient.fromWasm(wasmExports, host);
  let unregister: (() => void) | null = null;

  const cancelAllInFlight = (): void => {
    for (const entry of inFlight.values()) {
      if (entry.timer !== undefined) clearTimeout(entry.timer);
      entry.ac.abort();
    }
    inFlight.clear();
  };

  const dispose = (): void => {
    if (disposed) return;
    disposed = true;
    cancelAllInFlight();
    const unreg = unregister;
    unregister = null;
    if (unreg) {
      unreg();
    } else {
      client.dispose();
    }
  };

  if (router) {
    unregister = registerQueryRouter(client, router, {
      events: (signal) => host.events(QueryClient.SERVICE_ID, signal),
      onDispose: () => {
        disposed = true;
        cancelAllInFlight();
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}

/**
 * Registers a `QueryClient` instance on a `WasmServiceRouter` for wire-level `fromTransport`
 * dispatch across all sync methods, async `fetch`/`runAction`, and push events.
 */
export function registerQueryRouter(
  client: Pick<
    QueryClient,
    | 'createClient'
    | 'destroyClient'
    | 'liveClientCount'
    | 'subscribe'
    | 'unsubscribe'
    | 'unsubscribeWithEnabled'
    | 'adjustSlotEnabled'
    | 'read'
    | 'isStale'
    | 'liveSlotCount'
    | 'fetch'
    | 'runAction'
    | 'setQueryData'
    | 'invalidateTag'
    | 'invalidateAll'
    | 'clear'
    | 'dehydrate'
    | 'hydrate'
    | 'onFocus'
    | 'onReconnect'
    | 'dispose'
  >,
  router: _nv.WasmServiceRouter,
  hooks?: {
    events?: (signal?: AbortSignal) => AsyncIterable<_nv.DirectEventEnvelope>;
    onDispose?: () => void;
  },
): () => void {
  return router.register(QueryClient.SERVICE_ID, {
    invokeSync(methodId: number, request: Uint8Array): Uint8Array {
      switch (methodId) {
        case QueryMethods.createClient: {
          const r = new _nv.WireReader(request);
          const cfg = decodeQueryClientConfigWire(r);
          r.requireEnd();
          const h = client.createClient(cfg);
          const w = new _nv.WireWriter();
          w.putU64(h.requireRawValue());
          return w.toBytes();
        }
        case QueryMethods.destroyClient: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          r.requireEnd();
          client.destroyClient(new QueryClientHandle(raw));
          return new Uint8Array(0);
        }
        case QueryMethods.liveClientCount: {
          const w = new _nv.WireWriter();
          w.putU32(client.liveClientCount());
          return w.toBytes();
        }
        case QueryMethods.subscribe: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const procName = r.readStr();
          const argBytes = r.readBytes();
          const tagCount = r.readU32();
          const tags: string[] = [];
          for (let i = 0; i < tagCount; i++) tags.push(r.readStr());
          const opts = decodeQueryOptionsWire(r);
          r.requireEnd();
          const slot = client.subscribe(new QueryClientHandle(raw), procName, argBytes, tags, opts);
          const w = new _nv.WireWriter();
          w.putU64(slot);
          return w.toBytes();
        }
        case QueryMethods.unsubscribe: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const handle = r.readU64();
          r.requireEnd();
          client.unsubscribe(new QueryClientHandle(raw), handle);
          return new Uint8Array(0);
        }
        case QueryMethods.unsubscribeWithEnabled: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const handle = r.readU64();
          const wasEnabled = r.readBool();
          r.requireEnd();
          client.unsubscribeWithEnabled(new QueryClientHandle(raw), handle, wasEnabled);
          return new Uint8Array(0);
        }
        case QueryMethods.adjustSlotEnabled: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const handle = r.readU64();
          const wasEnabled = r.readBool();
          const nowEnabled = r.readBool();
          r.requireEnd();
          client.adjustSlotEnabled(new QueryClientHandle(raw), handle, wasEnabled, nowEnabled);
          return new Uint8Array(0);
        }
        case QueryMethods.read: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const handle = r.readU64();
          r.requireEnd();
          const snap = client.read(new QueryClientHandle(raw), handle);
          const w = new _nv.WireWriter();
          encodeQuerySnapshotWire(w, snap);
          return w.toBytes();
        }
        case QueryMethods.isStale: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const handle = r.readU64();
          r.requireEnd();
          const w = new _nv.WireWriter();
          w.putU8(client.isStale(new QueryClientHandle(raw), handle) ? 1 : 0);
          return w.toBytes();
        }
        case QueryMethods.liveSlotCount: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          r.requireEnd();
          const w = new _nv.WireWriter();
          w.putU32(client.liveSlotCount(new QueryClientHandle(raw)));
          return w.toBytes();
        }
        case QueryMethods.setQueryData: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const procName = r.readStr();
          const argBytes = r.readBytes();
          const dataBytes = r.readBytes();
          r.requireEnd();
          client.setQueryData(new QueryClientHandle(raw), procName, argBytes, dataBytes);
          return new Uint8Array(0);
        }
        case QueryMethods.invalidateTag: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const tag = r.readStr();
          r.requireEnd();
          const w = new _nv.WireWriter();
          w.putU32(client.invalidateTag(new QueryClientHandle(raw), tag));
          return w.toBytes();
        }
        case QueryMethods.invalidateAll: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          r.requireEnd();
          const w = new _nv.WireWriter();
          w.putU32(client.invalidateAll(new QueryClientHandle(raw)));
          return w.toBytes();
        }
        case QueryMethods.clear: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          r.requireEnd();
          client.clear(new QueryClientHandle(raw));
          return new Uint8Array(0);
        }
        case QueryMethods.dehydrate: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          r.requireEnd();
          return client.dehydrate(new QueryClientHandle(raw));
        }
        case QueryMethods.hydrate: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const nv0qBytes = r.readBytes();
          r.requireEnd();
          const w = new _nv.WireWriter();
          w.putU32(client.hydrate(new QueryClientHandle(raw), nv0qBytes));
          return w.toBytes();
        }
        case QueryMethods.onFocus: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          r.requireEnd();
          const handles = client.onFocus(new QueryClientHandle(raw));
          const w = new _nv.WireWriter();
          w.putU32(handles.length);
          for (const h of handles) w.putU64(h);
          return w.toBytes();
        }
        case QueryMethods.onReconnect: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          r.requireEnd();
          const handles = client.onReconnect(new QueryClientHandle(raw));
          const w = new _nv.WireWriter();
          w.putU32(handles.length);
          for (const h of handles) w.putU64(h);
          return w.toBytes();
        }
        default:
          throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown query sync method ${methodId}`);
      }
    },
    async invokeAsync(
      methodId: number,
      request: Uint8Array,
      options?: _nv.DirectCallOptions,
    ): Promise<Uint8Array> {
      switch (methodId) {
        case QueryMethods.fetch: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const handle = r.readU64();
          r.requireEnd();
          const snap = await client.fetch(new QueryClientHandle(raw), handle, options);
          const w = new _nv.WireWriter();
          encodeQuerySnapshotWire(w, snap);
          return w.toBytes();
        }
        case QueryMethods.runAction: {
          const r = new _nv.WireReader(request);
          const raw = r.readU64();
          const procName = r.readStr();
          const argBytes = r.readBytes();
          r.requireEnd();
          return client.runAction(new QueryClientHandle(raw), procName, argBytes, options);
        }
        default:
          throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown query async method ${methodId}`);
      }
    },
    events(signal?: AbortSignal) {
      if (hooks?.events) return hooks.events(signal);
      return (async function* empty() {})();
    },
    dispose() {
      if (hooks?.onDispose) {
        hooks.onDispose();
      } else {
        client.dispose();
      }
    },
  });
}

interface NodeFsLike {
  existsSync?(path: string | URL): boolean;
  readFileSync?(path: string | URL): Uint8Array;
}

interface NodeProcessLike {
  env?: Record<string, string | undefined>;
}

/**
 * Resolves the built `nativeview_query.wasm` bytes on Node/CI from `NV_QUERY_WASM`,
 * `CARGO_TARGET_DIR`, or standard workspace `target/wasm32-unknown-unknown/{wasm-release,release,debug}/`
 * build outputs. Returns `null` when the WASM artifact has not been built.
 */
export async function tryResolveQueryWasmBytes(): Promise<Uint8Array | null> {
  const proc = (globalThis as { process?: NodeProcessLike }).process;
  const fs = (await import(/* @vite-ignore */ 'node:' + 'fs')) as NodeFsLike;
  const envPath = proc?.env?.NV_QUERY_WASM;
  const candidates: (string | URL)[] = [];
  if (envPath) {
    candidates.push(envPath);
  } else {
    const targetDir = proc?.env?.CARGO_TARGET_DIR;
    if (targetDir) {
      const normalized = targetDir.replace(/[\\/]+$/, '');
      for (const profile of ['wasm-release', 'release', 'debug']) {
        candidates.push(`${normalized}/wasm32-unknown-unknown/${profile}/nativeview_query.wasm`);
      }
    }
    let cur: URL | null = new URL('./', import.meta.url);
    for (let depth = 0; depth < 6 && cur; depth += 1) {
      if (fs.existsSync?.(new URL('Cargo.toml', cur))) {
        for (const profile of ['wasm-release', 'release', 'debug']) {
          candidates.push(
            new URL(`target/wasm32-unknown-unknown/${profile}/nativeview_query.wasm`, cur),
          );
        }
      }
      const parent: URL = new URL('../', cur);
      cur = parent.href === cur.href ? null : parent;
    }
  }
  for (const candidate of candidates) {
    if (fs.existsSync?.(candidate) && fs.readFileSync) {
      return new Uint8Array(fs.readFileSync(candidate));
    }
  }
  return null;
}

/**
 * Resolves the built `nativeview_query.wasm` path on Node/CI from `NV_QUERY_WASM` or standard
 * workspace `target/wasm32-unknown-unknown/{wasm-release,release,debug}/` build outputs.
 */
export async function resolveQueryWasmBytes(): Promise<Uint8Array> {
  const bytes = await tryResolveQueryWasmBytes();
  if (bytes !== null) return bytes;
  throw new Error(
    'nativeview_query.wasm not found; build with `cargo xtask module build query --target wasm32-unknown-unknown`',
  );
}
