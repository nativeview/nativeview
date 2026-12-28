// @ts-check
/**
 * Browser `fetch()` executor and lifecycle-safe `sendBrowserBeacon` for `nativeview-http`.
 */

import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { extractResourceTimingMetrics } from './metrics.js';
import {
  HttpStatus,
  buildMultipartBody,
  buildRequestInit,
  httpStatusError,
  idleTimer,
  isHttpStatusError,
  resolveMethod,
  resolveRequestBounds,
  resolveStreamAndTransferBounds,
  startTimer,
  validateBrowserUrl,
} from './request.js';

export {
  HttpStatus,
  buildMultipartBody,
  buildRequestInit,
  httpStatusError,
  isHttpStatusError,
  resolveMethod,
  resolveRequestBounds,
  resolveStreamAndTransferBounds,
  validateBrowserUrl,
};

/**
 * @typedef {import('./request.js').HttpHeader} HttpHeader
 * @typedef {import('./request.js').BrowserHttpRequest} BrowserHttpRequest
 * @typedef {import('./request.js').BrowserWebFetchOptions} BrowserWebFetchOptions
 * @typedef {import('./request.js').BrowserBodySource} BrowserBodySource
 * @typedef {import('./request.js').BrowserMultipartPart} BrowserMultipartPart
 * @typedef {import('./metrics.js').BrowserHttpMetrics} BrowserHttpMetrics
 * @typedef {import('./metrics.js').PerformanceLike} PerformanceLike
 * @typedef {{
 *   status: number,
 *   headers: HttpHeader[],
 *   body: Uint8Array,
 *   bodyChunks?: Uint8Array[],
 *   bodyBytes?: number,
 *   finalUrl: string,
 *   protocol: number,
 *   metrics: BrowserHttpMetrics,
 * }} BrowserHttpResponse
 * @typedef {{
 *   promise: Promise<BrowserHttpResponse>,
 *   cancel: () => void,
 * }} CancellableHttpCall
 */

/**
 * Extracts raw bytes from a beacon request body and enforces `NvHttpPolicy.maxBeaconBytes`.
 * @param {BrowserHttpRequest} req
 * @returns {Uint8Array<ArrayBuffer>}
 */
function extractBeaconBytes(req) {
  /** @type {Uint8Array} */
  let raw = new Uint8Array(0);
  if (req.bodySource) {
    if (req.bodySource.tag === 'Empty') {
      raw = new Uint8Array(0);
    } else if (req.bodySource.tag === 'Bytes') {
      raw = req.bodySource.value;
    } else {
      throw httpStatusError(
        HttpStatus.InvalidArg,
        `send_beacon only supports Empty or Bytes body sources (got ${req.bodySource.tag})`,
      );
    }
  } else if (req.body instanceof Uint8Array) {
    raw = req.body;
  } else if (req.body !== null && req.body !== undefined) {
    throw httpStatusError(HttpStatus.InvalidArg, 'send_beacon requires Uint8Array body');
  }
  if (raw.byteLength > NvHttpPolicy.maxBeaconBytes) {
    throw httpStatusError(
      HttpStatus.InvalidArg,
      `HTTP beacon payload (${raw.byteLength}) exceeds limit (${NvHttpPolicy.maxBeaconBytes})`,
    );
  }
  return /** @type {Uint8Array<ArrayBuffer>} */ (
    raw.buffer instanceof ArrayBuffer ? raw : new Uint8Array(raw)
  );
}

/**
 * Dispatches a lifecycle-safe browser beacon bounded by `NvHttpPolicy.maxBeaconBytes`.
 *
 * Uses `fetch(..., { keepalive: true })` with `navigator.sendBeacon` fallback for header-free POST.
 * Also supports the legacy 4-arg positional `(rawUrl, body, contentType, beaconImpl)` form.
 *
 * @param {string | BrowserHttpRequest} reqOrUrl
 * @param {Uint8Array | null | {
 *   fetchImpl?: typeof globalThis.fetch | null,
 *   beaconImpl?: ((url: string, data?: BodyInit | null) => boolean) | null,
 *   preferNavigatorBeacon?: boolean,
 * }} [bodyOrOpts]
 * @param {string} [contentType]
 * @param {((url: string, data?: BodyInit | null) => boolean) | null} [legacyBeaconImpl]
 * @returns {boolean}
 */
export function sendBrowserBeacon(reqOrUrl, bodyOrOpts, contentType, legacyBeaconImpl) {
  if (typeof reqOrUrl === 'string') {
    const targetUrl = validateBrowserUrl(reqOrUrl);
    const bytes = bodyOrOpts instanceof Uint8Array ? new Uint8Array(bodyOrOpts) : new Uint8Array(0);
    if (bytes.byteLength > NvHttpPolicy.maxBeaconBytes) {
      throw httpStatusError(
        HttpStatus.InvalidArg,
        `HTTP beacon payload (${bytes.byteLength}) exceeds limit (${NvHttpPolicy.maxBeaconBytes})`,
      );
    }
    const fn =
      typeof legacyBeaconImpl === 'function'
        ? legacyBeaconImpl
        : typeof globalThis.navigator?.sendBeacon === 'function'
          ? globalThis.navigator.sendBeacon.bind(globalThis.navigator)
          : null;
    if (fn) {
      const payload =
        typeof Blob === 'function' && contentType ? new Blob([bytes], { type: contentType }) : bytes;
      return Boolean(fn(targetUrl, payload));
    }
    if (typeof globalThis.fetch === 'function') {
      /** @type {RequestInit} */
      const init = { method: 'POST', keepalive: true, body: bytes.byteLength > 0 ? bytes : undefined };
      if (contentType) init.headers = { 'content-type': contentType };
      void Promise.resolve(globalThis.fetch(targetUrl, init)).catch(() => {});
      return true;
    }
    throw httpStatusError(HttpStatus.Unsupported, 'neither navigator.sendBeacon nor fetch is available');
  }

  const opts = bodyOrOpts && !(bodyOrOpts instanceof Uint8Array) ? bodyOrOpts : {};
  const bytes = extractBeaconBytes(reqOrUrl);
  const built = buildRequestInit({
    ...reqOrUrl,
    method: reqOrUrl.method ?? 'POST',
    bodySource: bytes.byteLength > 0 ? { tag: 'Bytes', value: bytes } : { tag: 'Empty' },
    webOptions: { ...(reqOrUrl.webOptions ?? {}), keepalive: true },
  });

  const hdrs = Array.isArray(reqOrUrl.headers) ? reqOrUrl.headers : [];
  const headerFreePost =
    built.method === 'POST' &&
    hdrs.every((h) => h.name.toLowerCase() === 'content-type') &&
    !reqOrUrl.webOptions?.integrity &&
    !reqOrUrl.webOptions?.referrerPolicy &&
    reqOrUrl.webOptions?.mode === undefined;

  const beaconFn =
    typeof opts.beaconImpl === 'function'
      ? opts.beaconImpl
      : opts.beaconImpl === null
        ? null
        : typeof globalThis.navigator?.sendBeacon === 'function'
          ? globalThis.navigator.sendBeacon.bind(globalThis.navigator)
          : null;
  const fetchFn =
    typeof opts.fetchImpl === 'function'
      ? opts.fetchImpl
      : opts.fetchImpl === null
        ? null
        : typeof globalThis.fetch === 'function'
          ? globalThis.fetch
          : null;

  const tryNavigatorBeacon = () => {
    if (!beaconFn || !headerFreePost) return null;
    const ct = hdrs.find((h) => h.name.toLowerCase() === 'content-type')?.value;
    const payload = typeof Blob === 'function' && ct ? new Blob([bytes], { type: ct }) : bytes;
    return Boolean(beaconFn(built.targetUrl, payload));
  };

  if (opts.preferNavigatorBeacon) {
    const sent = tryNavigatorBeacon();
    if (sent !== null) return sent;
  }

  if (fetchFn) {
    try {
      const p = fetchFn(built.targetUrl, built.init);
      if (p && typeof p.catch === 'function') p.catch(() => {});
      return true;
    } catch {
      const fallback = tryNavigatorBeacon();
      if (fallback !== null) return fallback;
      return false;
    }
  }

  const fallback = tryNavigatorBeacon();
  if (fallback !== null) return fallback;
  throw httpStatusError(HttpStatus.Unsupported, 'neither fetch(keepalive) nor navigator.sendBeacon is available');
}

/**
 * Starts a cancellable browser `fetch()` request enforcing `NvHttpPolicy` bounds and capturing
 * `PerformanceResourceTiming` metrics.
 *
 * When `keepChunks` is `true`, multi-chunk `ReadableStream` bodies are returned directly in
 * `bodyChunks` without JS-side chunk concatenation so callers writing into WASM linear memory
 * perform only the single forced JS -> WASM copy.
 * @param {BrowserHttpRequest} req
 * @param {typeof globalThis.fetch} [fetchImpl]
 * @param {PerformanceLike | null} [perfImpl]
 * @param {boolean} [keepChunks]
 * @returns {CancellableHttpCall}
 */
/** @param {{ cancel?: () => unknown } | null | undefined} s */
const cancelQuiet = (s) => { try { Promise.resolve(s?.cancel?.()).catch(() => {}); } catch { /* ignore */ } };

export function sendBrowserHttp(req, fetchImpl = globalThis.fetch, perfImpl = undefined, keepChunks = false) {
  const ac = new AbortController();
  let timedOut = false;
  let timer = /** @type {ReturnType<typeof setTimeout> | null} */ (null);

  const cancel = () => {
    if (timer !== null) { clearTimeout(timer); timer = null; }
    try { ac.abort('cancelled'); } catch { /* ignore duplicate abort */ }
  };

  const promise = (async () => {
    if (typeof fetchImpl !== 'function') throw httpStatusError(HttpStatus.Unsupported, 'globalThis.fetch is unavailable');
    const { targetUrl, method, init, timeoutMs, readTimeoutMs, maxResponseBytes, maxRedirects, requestWireBytes } =
      buildRequestInit(req, ac.signal);

    const expire = () => { timedOut = true; ac.abort('timeout'); };
    timer = startTimer(expire, timeoutMs);
    const idle = idleTimer(expire, readTimeoutMs);
    idle.reset();

    const perf = perfImpl === undefined ? globalThis.performance : perfImpl;
    const now = () => (typeof perf?.now === 'function' ? perf.now() : Date.now());
    const startMs = now();

    try {
      const res = await fetchImpl(targetUrl, init);
      const finalUrl = res.url || targetUrl;

      if (maxRedirects === 0 && res.type === 'opaqueredirect') {
        cancelQuiet(res.body);
        const metrics = extractResourceTimingMetrics({
          requestUrl: targetUrl, finalUrl, startMs, endMs: now(), decodedBytes: 0, requestWireBytes, perf,
        });
        return {
          status: res.status || 302, headers: [], body: new Uint8Array(0),
          bodyChunks: [], bodyBytes: 0, finalUrl, protocol: metrics.protocol, metrics,
        };
      }

      /** @type {Uint8Array} */
      let outBody = new Uint8Array(0);
      /** @type {Uint8Array[]} */
      let outChunks = [];
      let totalBodyBytes = 0;
      if (method === 'HEAD' || res.status === 204 || res.status === 304) {
        cancelQuiet(res.body);
      } else {
        const contentLength = res.headers?.get('content-length');
        if (contentLength !== null && contentLength !== undefined) {
          const declared = Number(contentLength);
          if (Number.isFinite(declared) && declared > maxResponseBytes) {
            cancelQuiet(res.body);
            throw httpStatusError(HttpStatus.IoError, `response Content-Length (${declared}) exceeded cap (${maxResponseBytes})`);
          }
        }
        if (res.body && typeof res.body.getReader === 'function') {
          const reader = res.body.getReader();
          /** @type {Uint8Array[]} */
          const chunks = [];
          let total = 0;
          let finished = false;
          try {
            for (;;) {
              const { done, value } = await reader.read();
              idle.reset();
              if (done) { finished = true; break; }
              if (!value || value.byteLength === 0) continue;
              total += value.byteLength;
              if (total > maxResponseBytes) {
                throw httpStatusError(HttpStatus.IoError, `response body (${total} bytes) exceeded cap (${maxResponseBytes})`);
              }
              chunks.push(value);
            }
          } finally {
            if (!finished) cancelQuiet(reader);
            try { reader.releaseLock?.(); } catch { /* ignore */ }
          }
          totalBodyBytes = total;
          if (keepChunks) {
            outChunks = chunks;
            if (chunks.length === 1 && chunks[0]) outBody = chunks[0];
          } else if (chunks.length === 1) {
            outBody = chunks[0] ?? new Uint8Array(0);
            outChunks = [outBody];
          } else if (chunks.length > 1) {
            outBody = new Uint8Array(total);
            let off = 0;
            for (const chunk of chunks) { outBody.set(chunk, off); off += chunk.byteLength; }
            outChunks = [outBody];
          }
        } else {
          const ab = await res.arrayBuffer();
          if (ab.byteLength > maxResponseBytes) {
            throw httpStatusError(HttpStatus.IoError, `response body (${ab.byteLength} bytes) exceeded cap (${maxResponseBytes})`);
          }
          outBody = new Uint8Array(ab);
          totalBodyBytes = outBody.byteLength;
          if (totalBodyBytes > 0) outChunks = [outBody];
        }
      }

      /** @type {HttpHeader[]} */
      const respHeaders = [];
      if (res.headers && typeof res.headers.forEach === 'function') {
        res.headers.forEach((value, name) => respHeaders.push({ name, value }));
      }
      const metrics = extractResourceTimingMetrics({
        requestUrl: targetUrl, finalUrl, startMs, endMs: now(), decodedBytes: totalBodyBytes, requestWireBytes, perf,
      });
      return {
        status: res.status, headers: respHeaders, body: outBody,
        bodyChunks: outChunks, bodyBytes: totalBodyBytes, finalUrl, protocol: metrics.protocol, metrics,
      };
    } catch (err) {
      if (isHttpStatusError(err)) throw err;
      if (timedOut) throw httpStatusError(HttpStatus.IoError, 'browser fetch timed out');
      if (ac.signal.aborted) throw httpStatusError(HttpStatus.Cancelled, 'browser fetch cancelled');
      throw httpStatusError(HttpStatus.IoError, err instanceof Error ? err.message : String(err));
    } finally {
      idle.stop();
      if (timer !== null) { clearTimeout(timer); timer = null; }
    }
  })();

  return { promise, cancel };
}
