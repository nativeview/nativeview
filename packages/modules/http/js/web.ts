import * as _nv from '@nativeview/host';
import {
  HttpClient,
  HttpEvents,
  decodeDownloadRequestWire,
  decodeHttpRequestWire,
  decodeHttpRedirectPolicyWire,
  decodeHttpSchemePolicyRaw,
  decodeResumeTransferRequestWire,
  decodeUploadRequestWire,
  encodeHttpHeaderWire,
  encodeHttpResponseHeadWire,
  encodeHttpTransactionMetricsWire,
  encodeTransferInfoWire,
  encodeTransferProgressWire,
  encodeTransferStateEventWire,
  type HttpDirectWasmExports,
  type HttpProtocol,
  type HttpRequest,
  type HttpTransferState,
} from '../web/ts/http_hybrid.generated.ts';
import { HTTP_METHOD_NAMES, SCHEME_NAMES, statusCodeFromError, toBrowserRequest, toWireMetrics } from './convert.ts';
import { createHttpRouterHandler } from './router.ts';
import {
  HttpStatus,
  sendBrowserBeacon,
  sendBrowserHttp,
} from '../web/js/fetch.js';
import { openBrowserStream, type BrowserStreamController } from '../web/js/stream.js';
import {
  BrowserTransferManager,
  decodeResumeToken,
  type ServiceWorkerContainerLike,
} from '../web/js/transfer.js';
import type { PerformanceLike } from '../web/js/metrics.js';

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
  nv_http_wasm_set_transfer_list(ptr: number, len: number): number;
  nv_http_wasm_set_resume_url(ptr: number, len: number): number;
}

export interface LoadHttpWasmOptions {
  readonly serviceWorker?: ServiceWorkerContainerLike | null;
  readonly perfImpl?: PerformanceLike | null;
  readonly beaconImpl?: ((url: string, data?: BodyInit | null) => boolean) | null;
  /**
   * Sends beacons with `navigator.sendBeacon` where it can express the request: a POST that may
   * follow every redirect, without headers other than one `Content-Type`, and without `webOptions`.
   * Unlike `fetch`, it sends the page's cookies to other origins too.
   */
  readonly preferNavigatorBeacon?: boolean;
}

export interface LoadedHttpModule {
  readonly client: HttpClient;
  readonly host: _nv.DirectWasmHost;
  readonly transfers: BrowserTransferManager;
  dispose(): void;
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
  const activeFetches = new Map<bigint, { sessionId: bigint; cancel: () => void }>();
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

  const wasmView = (ptr: number, len: number): Uint8Array => {
    const n = len >>> 0;
    if (n === 0) return _nv.EMPTY_BYTES;
    const start = ptr >>> 0;
    const mem = host.bytesView();
    if (start === 0 || start + n > mem.byteLength) {
      throw new _nv.DirectError(_nv.ModStatus.Codec, `invalid WASM slice ptr=${start} len=${n}`);
    }
    return typeof SharedArrayBuffer !== 'undefined' && mem.buffer instanceof SharedArrayBuffer
      ? mem.slice(start, start + n)
      : mem.subarray(start, start + n);
  };

  const withWasmBytes = <T>(bytes: Uint8Array, fn: (ptr: number, len: number) => T): T => {
    if (bytes.byteLength === 0) return fn(0, 0);
    const mark = host.mark();
    try {
      const ptr = host.bytes(bytes);
      return fn(ptr, host.len);
    } finally {
      host.release(mark);
    }
  };

  const transfers = new BrowserTransferManager({
    fetchImpl,
    serviceWorker: options.serviceWorker,
    perfImpl: options.perfImpl,
    onProgress(progress) {
      if (disposed || !host.hasEventListeners(HttpClient.SERVICE_ID)) return;
      const w = new _nv.WireWriter();
      encodeTransferProgressWire(w, progress);
      host.emitHostEvent(HttpClient.SERVICE_ID, HttpEvents.transferProgress, 0, w.toBytes());
    },
    onState(event) {
      if (disposed || !host.hasEventListeners(HttpClient.SERVICE_ID)) return;
      const w = new _nv.WireWriter();
      encodeTransferStateEventWire(w, {
        transferId: event.transferId,
        state: event.state as HttpTransferState,
        statusCode: event.statusCode,
        errorMessage: event.errorMessage,
        metrics: event.metrics ? toWireMetrics(event.metrics) : null,
      });
      host.emitHostEvent(HttpClient.SERVICE_ID, HttpEvents.transferState, 0, w.toBytes());
    },
  });

  const instance = await _nv.instantiateWasmModule(source, {
    ...host.imports(),
    nv_http_fetch: {
      start_fetch(requestId: bigint, reqPtr: number, reqLen: number): number {
        let req: HttpRequest;
        try {
          const r = host.readAt(reqPtr >>> 0, reqLen >>> 0);
          req = decodeHttpRequestWire(r);
          r.requireEnd();
        } catch {
          return _nv.ModStatus.Codec;
        }
        const call = sendBrowserHttp(toBrowserRequest(req, transfers.schemePolicy(req.sessionId)), fetchImpl, options.perfImpl, true);
        activeFetches.set(requestId, { sessionId: req.sessionId, cancel: call.cancel });
        void call.promise.then(
          (resp) => {
            activeFetches.delete(requestId);
            if (disposed) return;
            try {
              const chunks = resp.bodyChunks ?? (resp.body.byteLength > 0 ? [resp.body] : []);
              const bodyLen = resp.bodyBytes ?? resp.body.byteLength;
              if (bodyLen > _nv.WIRE_DEFAULT_MAX_BYTES) {
                wasmExports.nv_http_wasm_complete(requestId, _nv.ModStatus.IoError, 0, 0);
                return;
              }
              // Write head + raw ReadableStream chunks + tail straight into WASM linear memory
              // (1 copy per chunk; zero JS concat buffer and zero WireWriter body copy).
              const headW = new _nv.WireWriter();
              headW.putU16(resp.status);
              headW.putLen(resp.headers.length);
              for (const h of resp.headers) encodeHttpHeaderWire(headW, h);
              headW.putLen(bodyLen);
              const headView = headW.asView();

              const tailW = new _nv.WireWriter();
              tailW.putStr(resp.finalUrl);
              tailW.putU8(resp.protocol as HttpProtocol);
              tailW.putBool(true);
              encodeHttpTransactionMetricsWire(tailW, toWireMetrics(resp.metrics));
              const tailView = tailW.asView();

              const totalLen = headView.byteLength + bodyLen + tailView.byteLength;
              const mark = host.mark();
              try {
                const ptr = host.claim(totalLen);
                const mem = host.bytesView();
                mem.set(headView, ptr);
                let off = ptr + headView.byteLength;
                for (const chunk of chunks) {
                  if (chunk.byteLength > 0) { mem.set(chunk, off); off += chunk.byteLength; }
                }
                mem.set(tailView, off);
                wasmExports.nv_http_wasm_complete(requestId, 0, ptr, totalLen);
              } finally {
                host.release(mark);
              }
            } catch (err) {
              wasmExports.nv_http_wasm_complete(requestId, statusCodeFromError(err), 0, 0);
            }
          },
          (err) => {
            activeFetches.delete(requestId);
            if (!disposed) wasmExports.nv_http_wasm_complete(requestId, statusCodeFromError(err), 0, 0);
          },
        );
        return 0;
      },

      cancel_fetch(requestId: bigint): void {
        const active = activeFetches.get(requestId);
        activeFetches.delete(requestId);
        active?.cancel();
      },

      open_stream(
        streamId: bigint,
        sessionId: bigint,
        reqPtr: number,
        reqLen: number,
        initialReadCredits: number,
      ): number {
        let req: HttpRequest;
        try {
          const r = host.readAt(reqPtr >>> 0, reqLen >>> 0);
          req = decodeHttpRequestWire(r);
          r.requireEnd();
        } catch {
          return _nv.ModStatus.Codec;
        }
        try {
          const controller = openBrowserStream(
            toBrowserRequest(req, transfers.schemePolicy(req.sessionId)),
            {
              onHead(head) {
                if (disposed || !host.hasEventListeners(HttpClient.SERVICE_ID)) return;
                const w = new _nv.WireWriter();
                w.putU64(streamId);
                encodeHttpResponseHeadWire(w, {
                  status: head.status,
                  headers: head.headers,
                  finalUrl: head.finalUrl,
                  protocol: head.protocol as HttpProtocol,
                });
                host.emitHostEvent(HttpClient.SERVICE_ID, HttpEvents.responseHead, 0, w.toBytes());
              },
              onChunk(chunk, eof) {
                if (disposed || !host.hasEventListeners(HttpClient.SERVICE_ID)) return;
                // Frame `[u64 streamId][u32 len][chunk][u8 eof]` directly in JS (single copy,
                // zero WASM round-trip), slicing chunks > WIRE_DEFAULT_MAX_BYTES into valid frames.
                const max = _nv.WIRE_DEFAULT_MAX_BYTES;
                let off = 0;
                do {
                  const n = Math.min(chunk.byteLength - off, max);
                  const payload = new Uint8Array(13 + n);
                  const dv = new DataView(payload.buffer);
                  dv.setBigUint64(0, streamId, true);
                  dv.setUint32(8, n, true);
                  if (n > 0) payload.set(n === chunk.byteLength ? chunk : chunk.subarray(off, off + n), 12);
                  off += n;
                  payload[12 + n] = eof && off >= chunk.byteLength ? 1 : 0;
                  host.emitHostEvent(HttpClient.SERVICE_ID, HttpEvents.streamChunk, 0, payload);
                } while (off < chunk.byteLength);
              },
              onClosed(status, metrics) {
                activeStreams.delete(streamId);
                if (disposed || !host.hasEventListeners(HttpClient.SERVICE_ID)) return;
                const w = new _nv.WireWriter();
                w.putU64(streamId);
                w.putI32(status);
                if (metrics) {
                  w.putBool(true);
                  encodeHttpTransactionMetricsWire(w, toWireMetrics(metrics));
                } else {
                  w.putBool(false);
                }
                host.emitHostEvent(HttpClient.SERVICE_ID, HttpEvents.streamClosed, 0, w.toBytes());
              },
            },
            {
              initialReadCredits: initialReadCredits >>> 0,
              fetchImpl,
              perfImpl: options.perfImpl,
            },
          );
          activeStreams.set(streamId, { sessionId, controller });
          lastStreamId = streamId;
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

      write_stream_chunk(requestId: bigint, streamId: bigint, dataPtr: number, dataLen: number, eof: number): number {
        try {
          const entry = activeStreams.get(streamId);
          if (!entry) return HttpStatus.NotFound;
          const data = host.readBytes(dataPtr >>> 0, dataLen >>> 0);
          void entry.controller.writeChunk(data, eof !== 0).then(
            () => { if (!disposed) wasmExports.nv_http_wasm_write_chunk_done(requestId, 0); },
            (err) => { if (!disposed) wasmExports.nv_http_wasm_write_chunk_done(requestId, statusCodeFromError(err)); },
          );
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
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
          const r = host.readAt(reqPtr >>> 0, reqLen >>> 0);
          req = decodeHttpRequestWire(r);
          r.requireEnd();
        } catch {
          return _nv.ModStatus.Codec;
        }
        try {
          const ok = sendBrowserBeacon(toBrowserRequest(req, transfers.schemePolicy(req.sessionId)), {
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
          const r = host.readAt(reqPtr >>> 0, reqLen >>> 0);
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
          const r = host.readAt(reqPtr >>> 0, reqLen >>> 0);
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
        try {
          const transferId = host.readStr(idPtr >>> 0, idLen >>> 0);
          void transfers.pauseTransfer(transferId).then(
            (token) => {
              if (disposed) return;
              if (!token) wasmExports.nv_http_wasm_pause_complete(requestId, 0, 0, 0, 0);
              else withWasmBytes(token, (ptr, len) => wasmExports.nv_http_wasm_pause_complete(requestId, 0, 1, ptr, len));
            },
            (err) => { if (!disposed) wasmExports.nv_http_wasm_pause_complete(requestId, statusCodeFromError(err), 0, 0, 0); },
          );
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      resume_transfer(sessionId: bigint, reqPtr: number, reqLen: number): number {
        try {
          const r = host.readAt(reqPtr >>> 0, reqLen >>> 0);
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
          transfers.cancelTransfer(host.readStr(idPtr >>> 0, idLen >>> 0));
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      list_transfers(sessionId: bigint): number {
        try {
          const list = transfers.listTransfers(sessionId);
          const w = new _nv.WireWriter();
          w.putLen(list.length);
          for (const info of list) {
            encodeTransferInfoWire(w, { ...info, state: info.state as HttpTransferState });
          }
          return withWasmBytes(w.asView(), (ptr, len) => wasmExports.nv_http_wasm_set_transfer_list(ptr, len));
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      cancel_session(sessionId: bigint): void {
        for (const active of activeFetches.values()) {
          if (active.sessionId === sessionId) active.cancel();
        }
        for (const [streamId, st] of activeStreams) {
          if (st.sessionId === sessionId) {
            activeStreams.delete(streamId);
            st.controller.cancel();
          }
        }
        transfers.cancelSession(sessionId);
      },

      open_session(
        sessionId: bigint, omitCredentials: number, scheme: number, policyPtr: number, policyLen: number,
        idPtr: number, idLen: number,
      ): number {
        try {
          // Nothing is passed for the default policy, which leaves redirects to the browser.
          let redirectPolicy = null;
          if (policyLen > 0) {
            const reader = host.readAt(policyPtr >>> 0, policyLen >>> 0);
            redirectPolicy = decodeHttpRedirectPolicyWire(reader);
            reader.requireEnd();
          }
          transfers.openSession(sessionId, {
            schemePolicy: SCHEME_NAMES[decodeHttpSchemePolicyRaw(scheme)],
            redirectPolicy,
            omitCredentials: omitCredentials !== 0,
            backgroundId: idLen > 0 ? host.readStr(idPtr >>> 0, idLen >>> 0) : null,
          });
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      ack_background_session(idPtr: number, idLen: number): number {
        try {
          transfers.ackBackgroundSession(host.readStr(idPtr >>> 0, idLen >>> 0));
          return 0;
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      resume_url(tokenPtr: number, tokenLen: number): number {
        try {
          const { url } = decodeResumeToken(wasmView(tokenPtr, tokenLen));
          return withWasmBytes(_nv.encodeUtf8Strict(url), (ptr, len) =>
            wasmExports.nv_http_wasm_set_resume_url(ptr, len),
          );
        } catch (err) {
          return statusCodeFromError(err);
        }
      },

      random(): bigint {
        return globalThis.crypto.getRandomValues(new BigUint64Array(1))[0] ?? 1n;
      },

      has_background_fetch(): number {
        return transfers.hasBackgroundFetch() ? 1 : 0;
      },
    },
  });

  wasmExports = instance.exports as unknown as HttpWasmExportsV2;
  const client = HttpClient.fromWasm(wasmExports, host);
  // Finds out whether `capabilities` can offer background transfers.
  void transfers.resolveBackgroundFetch();

  let unregister: (() => void) | null = null;

  const cleanup = (): void => {
    for (const active of activeFetches.values()) active.cancel();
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
    if (unreg) unreg(); else client.dispose();
  };

  if (router) unregister = router.register(HttpClient.SERVICE_ID, createHttpRouterHandler(client, host, cleanup));
  return { client, host, transfers, dispose };
}

interface NodeFsLike { existsSync?(path: string | URL): boolean; readFileSync?(path: string | URL): Uint8Array; }
interface NodeProcessLike { env?: Record<string, string | undefined>; getBuiltinModule?(id: string): NodeFsLike | undefined; }

let _lazyHttpSource: _nv.WasmModuleSource | null = null;
let _lazyHttpLoad: Promise<LoadedHttpModule> | null = null;

/** Overrides the default WASM source used for lazy auto-loading by `new HttpClient()`. */
export function setDefaultHttpWasmSource(source: _nv.WasmModuleSource): void { _lazyHttpSource = source; _lazyHttpLoad = null; }

function resolveDefaultHttpWasmSource(): _nv.WasmModuleSource | null {
  if (_lazyHttpSource) return _lazyHttpSource;
  const proc = (globalThis as { process?: NodeProcessLike }).process;
  const fs = proc?.getBuiltinModule?.('node:fs');
  if (fs?.readFileSync) {
    const parentDir = new URL('../', import.meta.url);
    const candidates: Array<string | URL> = [
      ...(proc?.env?.NV_HTTP_WASM ? [proc.env.NV_HTTP_WASM] : []),
      new URL('wasm/nativeview_http.wasm', parentDir),
      new URL('wasm/nativeview_http.wasm', new URL('../', parentDir)),
    ];
    for (const c of candidates) {
      try { if (!fs.existsSync || fs.existsSync(c)) return fs.readFileSync(c); } catch { /* try next */ }
    }
    return null;
  }
  return typeof fetch === 'function' ? fetch(new URL('../wasm/nativeview_http.wasm', import.meta.url)) : null;
}

function ensureLazyHttpRegistered(): void {
  if (_nv.tryAutoLoadNativeModule('nativeview_http', {
    envVar: 'NV_HTTP_LIB', moduleUrl: import.meta.url,
    reregisterSymbol: 'nv_mod_http_reregister_runtime', unregisterSymbol: 'nv_mod_http_unregister_runtime',
  })) return;
  const router = _nv.getDefaultWasmRouter();
  if (router.has(HttpClient.SERVICE_ID)) return;
  router.register(HttpClient.SERVICE_ID, {
    async invokeAsync(methodId: number, request: Uint8Array, options?: _nv.DirectCallOptions): Promise<Uint8Array> {
      if (!_lazyHttpLoad) {
        const source = resolveDefaultHttpWasmSource();
        if (!source) throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'Http is not available: nativeview_http.wasm could not be located (set NV_HTTP_WASM or call loadHttpWasm).');
        _lazyHttpLoad = loadHttpWasm(source, router).catch((err) => { _lazyHttpLoad = null; throw err; });
      }
      await _lazyHttpLoad;
      return router.invokeAsync(HttpClient.SERVICE_ID, methodId, request, options);
    },
  });
}

_nv.NvServiceRegistry.registerDefaultModuleLoader(HttpClient.SERVICE_ID, ensureLazyHttpRegistered);
