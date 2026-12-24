import * as _nv from '@nativeview/host';
import {
  HttpClient,
  HttpMethod,
  decodeDownloadRequestWire,
  decodeHttpRequestWire,
  decodeResumeTransferRequestWire,
  decodeUploadRequestWire,
  encodeHttpResponseHeadWire,
  encodeHttpResponseWire,
  encodeHttpTransactionMetricsWire,
  encodeTransferInfoWire,
  encodeTransferProgressWire,
  encodeTransferStateEventWire,
  type HttpDirectWasmExports,
  type HttpProtocol,
  type HttpRequest,
  type HttpTransferState,
} from '../web/ts/http_hybrid.generated.ts';
import { createHttpRouterHandler } from './router.ts';
import {
  HttpStatus,
  isHttpStatusError,
  sendBrowserBeacon,
  sendBrowserHttp,
  type BrowserHttpRequest,
} from '../web/js/fetch.js';
import { openBrowserStream, type BrowserStreamController } from '../web/js/stream.js';
import {
  BrowserTransferManager,
  type ServiceWorkerContainerLike,
} from '../web/js/transfer.js';
import type { BrowserHttpMetrics, PerformanceLike } from '../web/js/metrics.js';

export * from '../web/ts/http_hybrid.generated.ts';

interface HttpWasmExportsV2 extends HttpDirectWasmExports {
  nv_http_wasm_complete(requestId: bigint, status: number, respPtr: number, respLen: number): void;
  nv_http_wasm_write_chunk_done(requestId: bigint, status: number): void;
  nv_http_wasm_pause_complete(
    requestId: bigint,
    status: number,
    hasToken: number,
    tokenPtr: number,
    tokenLen: number,
  ): void;
  nv_http_wasm_emit_response_head(streamId: bigint, ptr: number, len: number): number;
  nv_http_wasm_emit_stream_chunk(streamId: bigint, ptr: number, len: number, eof: number): number;
  nv_http_wasm_emit_stream_closed(
    streamId: bigint,
    status: number,
    hasMetrics: number,
    ptr: number,
    len: number,
  ): number;
  nv_http_wasm_emit_transfer_progress(ptr: number, len: number): number;
  nv_http_wasm_emit_transfer_state(ptr: number, len: number): number;
  nv_http_wasm_set_transfer_list(ptr: number, len: number): number;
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

const UTF8_DECODER = new TextDecoder();

export interface LoadHttpWasmOptions {
  readonly serviceWorker?: ServiceWorkerContainerLike | null;
  readonly perfImpl?: PerformanceLike | null;
  readonly beaconImpl?: ((url: string, data?: BodyInit | null) => boolean) | null;
  readonly preferNavigatorBeacon?: boolean;
}

export interface LoadedHttpModule {
  readonly client: HttpClient;
  readonly host: _nv.DirectWasmHost;
  readonly transfers: BrowserTransferManager;
  dispose(): void;
}

function statusCodeFromError(err: unknown): number {
  if (isHttpStatusError(err)) {
    return (err as { code: number }).code;
  }
  if (err instanceof _nv.DirectError) {
    return err.code;
  }
  return _nv.ModStatus.IoError;
}

function toBrowserRequest(req: HttpRequest): BrowserHttpRequest {
  return {
    method: HTTP_METHOD_NAMES[req.method] ?? 'GET',
    customMethod: req.customMethod,
    url: req.url,
    headers: req.headers,
    body: req.body,
    bodySource: req.bodySource,
    timeoutMs: req.timeoutMs,
    maxResponseBytes: req.maxResponseBytes,
    followRedirects: req.followRedirects,
    redirectPolicyOverride: req.redirectPolicyOverride,
    cachePolicyOverride: req.cachePolicyOverride,
    webOptions: req.webOptions,
  };
}

function toWireMetrics(m: BrowserHttpMetrics) {
  return {
    dnsMs: m.dnsMs,
    connectMs: m.connectMs,
    tlsMs: m.tlsMs,
    requestSendMs: m.requestSendMs,
    ttfbMs: m.ttfbMs,
    responseReadMs: m.responseReadMs,
    totalMs: m.totalMs,
    protocol: m.protocol as HttpProtocol,
    reusedConnection: m.reusedConnection,
    proxyUsed: m.proxyUsed,
    fromCache: m.fromCache,
    requestWireBytes: m.requestWireBytes,
    responseWireBytes: m.responseWireBytes,
    responseDecodedBytes: m.responseDecodedBytes,
    remoteIp: m.remoteIp,
  };
}

/**
 * Loads the standalone `nativeview_http.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` + full v2 browser transport (`fetch`, credit-gated `ReadableStream`,
 * `FormData`/`Blob` multipart, `keepalive`/`sendBeacon`, `PerformanceResourceTiming`, and
 * Service Worker Background Fetch with foreground resumable fallback).
 */
export async function loadHttpWasm(
  source: _nv.WasmModuleSource,
  router: _nv.WasmServiceRouter | null = _nv.getDefaultWasmRouter(),
  fetchImpl: typeof fetch = globalThis.fetch.bind(globalThis),
  options: LoadHttpWasmOptions = {},
): Promise<LoadedHttpModule> {
  const host = new _nv.DirectWasmHost();
  const activeFetches = new Map<bigint, () => void>();
  const activeStreams = new Map<bigint, { sessionId: bigint; controller: BrowserStreamController }>();
  let lastStreamId = 0n;
  /**
   * A caller cannot know yet that a stream has ended when it grants credits for the last chunk or
   * cancels, so neither is an error.
   */
  const statusWithoutStream = (streamId: bigint): number =>
    streamId > 0n && streamId <= lastStreamId ? HttpStatus.Ok : HttpStatus.NotFound;
  let wasmExports!: HttpWasmExportsV2;
  let disposed = false;

  const copyFromWasm = (ptr: number, len: number): Uint8Array => {
    const n = len >>> 0;
    if (n === 0) return new Uint8Array(0);
    return new Uint8Array(wasmExports.memory.buffer, ptr >>> 0, n).slice();
  };

  const withWasmBytes = <T>(bytes: Uint8Array, fn: (ptr: number, len: number) => T): T => {
    if (bytes.byteLength === 0) return fn(0, 0);
    const ptr = wasmExports.nv_hybrid_alloc(bytes.byteLength) >>> 0;
    try {
      new Uint8Array(wasmExports.memory.buffer, ptr, bytes.byteLength).set(bytes);
      return fn(ptr, bytes.byteLength);
    } finally {
      wasmExports.nv_hybrid_free(ptr, bytes.byteLength);
    }
  };

  const transfers = new BrowserTransferManager({
    fetchImpl,
    serviceWorker: options.serviceWorker,
    perfImpl: options.perfImpl,
    onProgress(progress) {
      if (disposed || !wasmExports) return;
      const w = new _nv.WireWriter();
      encodeTransferProgressWire(w, progress);
      withWasmBytes(w.asView(), (ptr, len) => wasmExports.nv_http_wasm_emit_transfer_progress(ptr, len));
    },
    onState(event) {
      if (disposed || !wasmExports) return;
      const w = new _nv.WireWriter();
      encodeTransferStateEventWire(w, {
        transferId: event.transferId,
        state: event.state as HttpTransferState,
        statusCode: event.statusCode,
        errorMessage: event.errorMessage,
        metrics: event.metrics ? toWireMetrics(event.metrics) : null,
      });
      withWasmBytes(w.asView(), (ptr, len) => wasmExports.nv_http_wasm_emit_transfer_state(ptr, len));
    },
  });

  const instance = await _nv.instantiateWasmModule(source, {
    ...host.imports(),
    nv_http_fetch: {
      start_fetch(requestId: bigint, reqPtr: number, reqLen: number): number {
        let req: HttpRequest;
        try {
          const r = new _nv.WireReader(copyFromWasm(reqPtr, reqLen));
          req = decodeHttpRequestWire(r);
          r.requireEnd();
        } catch {
          return _nv.ModStatus.Codec;
        }
        const call = sendBrowserHttp(toBrowserRequest(req), fetchImpl, options.perfImpl);
        activeFetches.set(requestId, call.cancel);
        void call.promise.then(
          (resp) => {
            activeFetches.delete(requestId);
            if (disposed) return;
            const w = new _nv.WireWriter();
            encodeHttpResponseWire(w, {
              status: resp.status,
              headers: resp.headers,
              body: resp.body,
              finalUrl: resp.finalUrl,
              protocol: resp.protocol as HttpProtocol,
              metrics: toWireMetrics(resp.metrics),
            });
            withWasmBytes(w.asView(), (ptr, len) =>
              wasmExports.nv_http_wasm_complete(requestId, 0, ptr, len),
            );
          },
          (err) => {
            activeFetches.delete(requestId);
            if (disposed) return;
            wasmExports.nv_http_wasm_complete(requestId, statusCodeFromError(err), 0, 0);
          },
        );
        return 0;
      },

      cancel_fetch(requestId: bigint): void {
        const cancel = activeFetches.get(requestId);
        activeFetches.delete(requestId);
        cancel?.();
      },

      open_stream(
        streamId: bigint,
        sessionId: bigint,
        reqPtr: number,
        reqLen: number,
        initialReadCredits: number,
      ): number {
        lastStreamId = streamId;
        let req: HttpRequest;
        try {
          const r = new _nv.WireReader(copyFromWasm(reqPtr, reqLen));
          req = decodeHttpRequestWire(r);
          r.requireEnd();
        } catch {
          return _nv.ModStatus.Codec;
        }
        try {
          const controller = openBrowserStream(
            toBrowserRequest(req),
            {
              onHead(head) {
                if (disposed) return;
                const w = new _nv.WireWriter();
                encodeHttpResponseHeadWire(w, {
                  status: head.status,
                  headers: head.headers,
                  finalUrl: head.finalUrl,
                  protocol: head.protocol as HttpProtocol,
                });
                withWasmBytes(w.asView(), (ptr, len) =>
                  wasmExports.nv_http_wasm_emit_response_head(streamId, ptr, len),
                );
              },
              onChunk(chunk, eof) {
                if (disposed) return;
                withWasmBytes(chunk, (ptr, len) =>
                  wasmExports.nv_http_wasm_emit_stream_chunk(streamId, ptr, len, eof ? 1 : 0),
                );
              },
              onClosed(status, metrics) {
                activeStreams.delete(streamId);
                if (disposed) return;
                if (metrics) {
                  const w = new _nv.WireWriter();
                  encodeHttpTransactionMetricsWire(w, toWireMetrics(metrics));
                  withWasmBytes(w.asView(), (ptr, len) =>
                    wasmExports.nv_http_wasm_emit_stream_closed(streamId, status, 1, ptr, len),
                  );
                } else {
                  wasmExports.nv_http_wasm_emit_stream_closed(streamId, status, 0, 0, 0);
                }
              },
            },
            {
              initialReadCredits: initialReadCredits >>> 0,
              fetchImpl,
              perfImpl: options.perfImpl,
            },
          );
          activeStreams.set(streamId, { sessionId, controller });
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      grant_read_credits(streamId: bigint, additionalBytes: number): number {
        const entry = activeStreams.get(streamId);
        if (!entry) return statusWithoutStream(streamId);
        entry.controller.grantReadCredits(additionalBytes >>> 0);
        return 0;
      },

      write_stream_chunk(
        requestId: bigint,
        streamId: bigint,
        dataPtr: number,
        dataLen: number,
        eof: number,
      ): number {
        const entry = activeStreams.get(streamId);
        if (!entry) return HttpStatus.NotFound;
        const data = copyFromWasm(dataPtr, dataLen);
        void entry.controller.writeChunk(data, eof !== 0).then(
          () => {
            if (!disposed) wasmExports.nv_http_wasm_write_chunk_done(requestId, 0);
          },
          (err) => {
            if (!disposed) {
              wasmExports.nv_http_wasm_write_chunk_done(requestId, statusCodeFromError(err));
            }
          },
        );
        return 0;
      },

      cancel_stream(streamId: bigint): number {
        const entry = activeStreams.get(streamId);
        if (!entry) return statusWithoutStream(streamId);
        activeStreams.delete(streamId);
        entry.controller.cancel();
        return 0;
      },

      send_beacon(reqPtr: number, reqLen: number): number {
        let req: HttpRequest;
        try {
          const r = new _nv.WireReader(copyFromWasm(reqPtr, reqLen));
          req = decodeHttpRequestWire(r);
          r.requireEnd();
        } catch {
          return _nv.ModStatus.Codec;
        }
        try {
          const ok = sendBrowserBeacon(toBrowserRequest(req), {
            fetchImpl,
            beaconImpl: options.beaconImpl,
            preferNavigatorBeacon: options.preferNavigatorBeacon,
          });
          return ok ? 1 : 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      start_download(sessionId: bigint, reqPtr: number, reqLen: number): number {
        try {
          const r = new _nv.WireReader(copyFromWasm(reqPtr, reqLen));
          const req = decodeDownloadRequestWire(r);
          r.requireEnd();
          transfers.startDownload(sessionId, {
            transferId: req.transferId,
            url: req.url,
            method: HTTP_METHOD_NAMES[req.method] ?? 'GET',
            headers: req.headers,
            destPath: req.destPath,
            conflictPolicy: req.conflictPolicy,
            expectedSha256: req.expectedSha256,
            mode: req.mode,
            timeoutMs: req.timeoutMs,
          });
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      start_upload(sessionId: bigint, reqPtr: number, reqLen: number): number {
        try {
          const r = new _nv.WireReader(copyFromWasm(reqPtr, reqLen));
          const req = decodeUploadRequestWire(r);
          r.requireEnd();
          transfers.startUpload(sessionId, {
            transferId: req.transferId,
            url: req.url,
            method: HTTP_METHOD_NAMES[req.method] ?? 'POST',
            headers: req.headers,
            body: req.body,
            mode: req.mode,
            timeoutMs: req.timeoutMs,
          });
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      pause_transfer(requestId: bigint, idPtr: number, idLen: number): number {
        const transferId = UTF8_DECODER.decode(copyFromWasm(idPtr, idLen));
        void transfers.pauseTransfer(transferId).then(
          (token) => {
            if (disposed) return;
            if (!token) {
              wasmExports.nv_http_wasm_pause_complete(requestId, 0, 0, 0, 0);
            } else {
              withWasmBytes(token, (ptr, len) =>
                wasmExports.nv_http_wasm_pause_complete(requestId, 0, 1, ptr, len),
              );
            }
          },
          (err) => {
            if (!disposed) {
              wasmExports.nv_http_wasm_pause_complete(requestId, statusCodeFromError(err), 0, 0, 0);
            }
          },
        );
        return 0;
      },

      resume_transfer(sessionId: bigint, reqPtr: number, reqLen: number): number {
        try {
          const r = new _nv.WireReader(copyFromWasm(reqPtr, reqLen));
          const req = decodeResumeTransferRequestWire(r);
          r.requireEnd();
          transfers.resumeTransfer(sessionId, {
            transferId: req.transferId,
            resumeToken: req.resumeToken,
            destPath: req.destPath,
            conflictPolicy: req.conflictPolicy,
            expectedSha256: req.expectedSha256,
            headers: req.headers,
            mode: req.mode,
            timeoutMs: req.timeoutMs,
          });
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      cancel_transfer(idPtr: number, idLen: number): number {
        try {
          transfers.cancelTransfer(UTF8_DECODER.decode(copyFromWasm(idPtr, idLen)));
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      list_transfers(sessionId: bigint): number {
        const list = transfers.listTransfers(sessionId);
        const w = new _nv.WireWriter();
        w.putLen(list.length);
        for (const info of list) {
          encodeTransferInfoWire(w, {
            transferId: info.transferId,
            sessionId: info.sessionId,
            url: info.url,
            isUpload: info.isUpload,
            state: info.state as HttpTransferState,
            bytesTransferred: info.bytesTransferred,
            totalBytes: info.totalBytes,
            destPath: info.destPath,
            statusCode: info.statusCode,
            errorMessage: info.errorMessage,
          });
        }
        return withWasmBytes(w.asView(), (ptr, len) =>
          wasmExports.nv_http_wasm_set_transfer_list(ptr, len),
        );
      },

      cancel_session(sessionId: bigint): void {
        for (const [streamId, st] of activeStreams) {
          if (st.sessionId === sessionId) {
            activeStreams.delete(streamId);
            st.controller.cancel();
          }
        }
        transfers.cancelSession(sessionId);
      },

      has_background_fetch(): number {
        return transfers.hasBackgroundFetch() ? 1 : 0;
      },
    },
  });

  wasmExports = instance.exports as unknown as HttpWasmExportsV2;
  const client = HttpClient.fromWasm(wasmExports, host);
  void transfers.syncBackgroundTransfers(0n);

  let unregister: (() => void) | null = null;

  const cleanup = (): void => {
    for (const cancel of activeFetches.values()) cancel();
    activeFetches.clear();
    for (const st of activeStreams.values()) st.controller.cancel();
    activeStreams.clear();
    transfers.cancelAll();
  };

  const dispose = (): void => {
    if (disposed) return;
    disposed = true;
    cleanup();
    const unreg = unregister;
    unregister = null;
    if (unreg) unreg();
    else client.dispose();
  };

  if (router) {
    unregister = router.register(HttpClient.SERVICE_ID, createHttpRouterHandler(client, host, cleanup));
  }

  return { client, host, transfers, dispose };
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
      await _lazyHttpLoad;
      return router.invokeAsync(HttpClient.SERVICE_ID, methodId, request, options);
    },
  });
}

_nv.NvServiceRegistry.registerDefaultModuleLoader(
  HttpClient.SERVICE_ID,
  ensureLazyHttpRegistered,
);
