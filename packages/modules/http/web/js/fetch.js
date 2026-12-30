// @ts-check
/**
 * Browser `fetch()` executor and lifecycle-safe `sendBrowserBeacon` for `nativeview-http`.
 */

import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { cancelQuiet, fetchBuffered } from './transport.js';
import { extractResourceTimingMetrics } from './metrics.js';
import {
  HttpStatus,
  buildMultipartBody,
  buildRequestInit,
  httpStatusError,
  isHttpStatusError,
  resolveMethod,
  resolveRequestBounds,
  resolveStreamAndTransferBounds,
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
  if (req.bodySource && req.body && (!(req.body instanceof Uint8Array) || req.body.byteLength > 0)) {
    throw httpStatusError(HttpStatus.InvalidArg, 'request cannot have both body and bodySource');
  }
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
      const init = { method: 'POST', keepalive: true, redirect: 'manual' };
      if (bytes.byteLength > 0) init.body = bytes;
      if (contentType) init.headers = { 'content-type': contentType };
      void Promise.resolve(globalThis.fetch(targetUrl, init)).then((res) => cancelQuiet(res?.body), () => {});
      return true;
    }
    throw httpStatusError(HttpStatus.Unsupported, 'neither navigator.sendBeacon nor fetch is available');
  }

  const opts = bodyOrOpts && !(bodyOrOpts instanceof Uint8Array) ? bodyOrOpts : {};
  const bytes = extractBeaconBytes(reqOrUrl);
  const built = buildRequestInit({
    ...reqOrUrl,
    method: reqOrUrl.method ?? 'POST',
    body: null,
    bodySource: bytes.byteLength > 0 ? { tag: 'Bytes', value: bytes } : { tag: 'Empty' },
    webOptions: { ...(reqOrUrl.webOptions ?? {}), keepalive: true },
  });

  const hdrs = Array.isArray(reqOrUrl.headers) ? reqOrUrl.headers : [];
  const headerFreePost =
    built.method === 'POST' &&
    hdrs.length <= 1 &&
    hdrs.every((h) => h.name.toLowerCase() === 'content-type') &&
    built.schemePolicy === 'HttpAndHttps' &&
    reqOrUrl.redirectPolicyOverride == null &&
    reqOrUrl.followRedirects === undefined &&
    reqOrUrl.cachePolicyOverride == null &&
    reqOrUrl.webOptions?.credentials === undefined &&
    reqOrUrl.webOptions?.cache === undefined &&
    reqOrUrl.webOptions?.priority === undefined &&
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
      void Promise.resolve(fetchFn(built.targetUrl, built.init)).then((res) => cancelQuiet(res?.body), () => {});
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
export function sendBrowserHttp(req, fetchImpl = globalThis.fetch, perfImpl = undefined, keepChunks = false) {
  const ac = new AbortController();
  const promise = (async () => {
    const plan = buildRequestInit(req, ac.signal);
    const perf = perfImpl === undefined ? globalThis.performance : perfImpl;
    const now = () => (typeof perf?.now === 'function' ? perf.now() : Date.now());
    const startMs = now();
    const { res, finalUrl, chunks, total } = await fetchBuffered(plan, fetchImpl, ac);
    let body = chunks.length === 1 && chunks[0] ? chunks[0] : new Uint8Array(0);
    if (!keepChunks && chunks.length > 1) {
      body = new Uint8Array(total);
      let offset = 0;
      for (const chunk of chunks) { body.set(chunk, offset); offset += chunk.byteLength; }
      chunks.length = 0;
      chunks.push(body);
    }
    /** @type {HttpHeader[]} */
    const headers = [];
    res.headers.forEach((value, name) => headers.push({ name, value }));
    const metrics = extractResourceTimingMetrics({
      requestUrl: plan.targetUrl, finalUrl, startMs, endMs: now(), decodedBytes: total,
      requestWireBytes: plan.requestWireBytes, perf,
    });
    return {
      status: res.status, headers, body, bodyChunks: chunks, bodyBytes: total,
      finalUrl, protocol: metrics.protocol, metrics,
    };
  })();
  return { promise, cancel: () => ac.abort('cancelled') };
}
