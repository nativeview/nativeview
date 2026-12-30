// @ts-check
/**
 * Browser `fetch()` executor and lifecycle-safe `sendBrowserBeacon` for `nativeview-http`.
 */

import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { cancelQuiet, fetchBuffered } from './transport.js';
import { clockOf, extractResourceTimingMetrics } from './metrics.js';
import { HttpStatus, buildRequestInit, httpStatusError, unshared } from './request.js';

export * from './request.js';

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
  return unshared(raw);
}

/**
 * Whether `navigator.sendBeacon` sends the same as `fetch` with this `init`. It only knows a URL, a
 * body and its type, and it follows every redirect.
 * @param {BrowserHttpRequest} req
 * @param {RequestInit} init
 */
function fitsNavigatorBeacon(req, init) {
  const headers = req.headers ?? [];
  const web = req.webOptions;
  return (
    init.method === 'POST' &&
    init.redirect === 'follow' &&
    headers.length <= 1 &&
    headers.every((h) => h.name.toLowerCase() === 'content-type') &&
    req.cachePolicyOverride == null &&
    web?.credentials === undefined &&
    web?.mode === undefined &&
    web?.cache === undefined &&
    web?.priority === undefined &&
    !web?.integrity &&
    !web?.referrerPolicy
  );
}

/**
 * Sends a request of at most `NvHttpPolicy.maxBeaconBytes` that outlives the page, and does not
 * wait for the answer. Returns whether the browser accepted it.
 *
 * It uses `fetch` with `keepalive`. `navigator.sendBeacon` takes over when `fetch` is missing or
 * fails at once, or first with `preferNavigatorBeacon`, for requests that it can express.
 * @param {BrowserHttpRequest} req
 * @param {{
 *   fetchImpl?: typeof globalThis.fetch | null,
 *   beaconImpl?: ((url: string, data?: BodyInit | null) => boolean) | null,
 *   preferNavigatorBeacon?: boolean,
 * }} [opts]
 * @returns {boolean}
 */
export function sendBrowserBeacon(req, opts = {}) {
  const bytes = extractBeaconBytes(req);
  const built = buildRequestInit({
    ...req,
    method: req.method ?? 'POST',
    body: null,
    bodySource: bytes.byteLength > 0 ? { tag: 'Bytes', value: bytes } : { tag: 'Empty' },
    webOptions: { ...(req.webOptions ?? {}), keepalive: true },
  });

  const { navigator } = globalThis;
  const beaconFn = opts.beaconImpl === undefined ? navigator?.sendBeacon?.bind(navigator) : opts.beaconImpl;
  const fetchFn = opts.fetchImpl === undefined ? globalThis.fetch : opts.fetchImpl;
  const tryNavigatorBeacon = () => {
    if (!beaconFn || !fitsNavigatorBeacon(req, built.init)) return null;
    const ct = req.headers?.[0]?.value;
    const payload = typeof Blob === 'function' && ct ? new Blob([bytes], { type: ct }) : bytes;
    return Boolean(beaconFn(built.targetUrl, payload));
  };

  if (opts.preferNavigatorBeacon || !fetchFn) {
    const sent = tryNavigatorBeacon();
    if (sent !== null) return sent;
  }
  if (fetchFn) {
    try {
      void Promise.resolve(fetchFn(built.targetUrl, built.init)).then((res) => cancelQuiet(res?.body), () => {});
      return true;
    } catch {
      return tryNavigatorBeacon() ?? false;
    }
  }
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
    const now = clockOf(perf);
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
