// @ts-check
/**
 * Credit-gated `ReadableStream` response streaming (and push-chunk request streaming)
 * for the `nativeview-http` browser leaf.
 *
 * Backpressure invariant:
 * `reader.read()` is NEVER invoked while remaining read credits are `0` or buffered
 * excess bytes remain undelivered. Excess bytes from an oversized chunk are retained
 * and sliced via zero-copy `.subarray()` views as `grantReadCredits()` refills the window.
 */

import { NvHttpPolicy } from './nv_http_policy.generated.js';
import {
  HttpStatus,
  buildRequestInit,
  httpStatusError,
  isHttpStatusError,
} from './fetch.js';
import { extractResourceTimingMetrics } from './metrics.js';
import { startTimer } from './request.js';

/**
 * @typedef {import('./fetch.js').BrowserHttpRequest} BrowserHttpRequest
 * @typedef {import('./fetch.js').HttpHeader} HttpHeader
 * @typedef {import('./metrics.js').BrowserHttpMetrics} BrowserHttpMetrics
 * @typedef {import('./metrics.js').PerformanceLike} PerformanceLike
 * @typedef {{
 *   status: number,
 *   headers: HttpHeader[],
 *   finalUrl: string,
 *   protocol: number,
 * }} BrowserResponseHead
 * @typedef {{
 *   onHead: (head: BrowserResponseHead) => void,
 *   onChunk: (chunk: Uint8Array, eof: boolean) => void,
 *   onClosed: (status: number, metrics: BrowserHttpMetrics | null) => void,
 * }} BrowserStreamCallbacks
 * @typedef {{
 *   initialReadCredits?: number,
 *   fetchImpl?: typeof globalThis.fetch,
 *   perfImpl?: PerformanceLike | null,
 * }} BrowserStreamOptions
 * @typedef {{
 *   grantReadCredits: (additionalBytes: number) => void,
 *   writeChunk: (data: Uint8Array, eof: boolean) => Promise<void>,
 *   cancel: () => void,
 *   done: Promise<void>,
 * }} BrowserStreamController
 */

const EMPTY_U8 = new Uint8Array(0);

/**
 * Opens a credit-gated streaming HTTP request over browser `fetch()` + `ReadableStream`.
 *
 * Validates request inputs synchronously (throwing a typed `HttpStatus` error on bad args)
 * before returning the stream controller.
 *
 * @param {BrowserHttpRequest} req
 * @param {BrowserStreamCallbacks} callbacks
 * @param {BrowserStreamOptions} [options]
 * @returns {BrowserStreamController}
 */
export function openBrowserStream(req, callbacks, options = {}) {
  const fetchImpl = options.fetchImpl ?? globalThis.fetch;
  if (typeof fetchImpl !== 'function') {
    throw httpStatusError(HttpStatus.Unsupported, 'globalThis.fetch is unavailable');
  }

  const ac = new AbortController();
  const built = buildRequestInit(req, ac.signal);
  const isPushUpload = req.bodySource?.tag === 'Stream';

  /** @type {ReadableStreamDefaultController<Uint8Array> | null} */
  let uploadController = null;
  let uploadClosed = false;
  let uploadBytesSent = 0;

  if (isPushUpload) {
    if (built.method === 'GET' || built.method === 'HEAD') {
      throw httpStatusError(
        HttpStatus.InvalidArg,
        `streaming request body is not allowed for ${built.method}`,
      );
    }
    const uploadStream = new ReadableStream({
      start(ctrl) {
        uploadController = ctrl;
      },
      cancel() {
        uploadClosed = true;
      },
    });
    /** @type {RequestInit & { duplex?: 'half' }} */
    const streamInit = built.init;
    streamInit.body = uploadStream;
    streamInit.duplex = 'half';
  }

  const perf = options.perfImpl === undefined ? globalThis.performance : options.perfImpl;
  const now = () => (typeof perf?.now === 'function' ? perf.now() : Date.now());
  const startMs = now();

  const initialCredits =
    options.initialReadCredits === undefined || options.initialReadCredits === null
      ? NvHttpPolicy.defaultStreamReadCredits
      : Math.max(0, Math.trunc(Number(options.initialReadCredits)));

  let credits = initialCredits;
  /** @type {Uint8Array | null} */
  let pending = null;
  let pendingOffset = 0;
  /** @type {ReadableStreamDefaultReader<Uint8Array> | null} */
  let reader = null;
  let headReady = false;
  let noBody = false;
  let eofReached = false;
  let pumping = false;
  let pumpRequested = false;
  let cancelled = false;
  let timedOut = false;
  let closed = false;
  let totalDecodedBytes = 0;
  let finalUrl = built.targetUrl;
  let timer = /** @type {ReturnType<typeof setTimeout> | null} */ (null);
  let resolveDone = () => {};
  const done = new Promise((r) => {
    resolveDone = () => r(undefined);
  });

  const clearTimer = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  };

  /**
   * Emits `onClosed` at most once and cleans up resources.
   * @param {number} status
   */
  const finish = (status) => {
    if (closed) return;
    closed = true;
    clearTimer();
    pending = null;
    pendingOffset = 0;
    const activeReader = reader;
    reader = null;
    if (activeReader) {
      try {
        if (eofReached && status === HttpStatus.Ok) {
          activeReader.releaseLock?.();
        } else {
          void activeReader.cancel().catch(() => {});
        }
      } catch {
        // ignore release/cancel errors on already-released reader
      }
    }
    if (uploadController && !uploadClosed) {
      uploadClosed = true;
      try {
        if (status === HttpStatus.Ok) {
          uploadController.close();
        } else {
          uploadController.error(httpStatusError(status, 'upload stream closed'));
        }
      } catch {
        // ignore already-closed controller
      }
    }
    const metrics = extractResourceTimingMetrics({
      requestUrl: built.targetUrl,
      finalUrl,
      startMs,
      endMs: now(),
      decodedBytes: totalDecodedBytes,
      requestWireBytes: built.requestWireBytes + uploadBytesSent,
      perf,
    });
    try {
      callbacks.onClosed(status, metrics);
    } finally {
      resolveDone();
    }
  };

  /**
   * Delivers buffered bytes and pulls from `reader` strictly while `credits > 0`.
   */
  const pump = async () => {
    if (pumping) {
      pumpRequested = true;
      return;
    }
    if (!headReady || closed || cancelled) return;
    pumping = true;
    try {
      for (;;) {
        pumpRequested = false;
        if (closed || cancelled) return;

        // 1. Drain any buffered leftover bytes before touching `reader.read()`.
        while (pending !== null && credits > 0 && !closed && !cancelled) {
          const avail = pending.byteLength - pendingOffset;
          const take = Math.min(avail, credits);
          const slice = pending.subarray(pendingOffset, pendingOffset + take);
          pendingOffset += take;
          credits -= take;
          totalDecodedBytes += take;
          if (pendingOffset >= pending.byteLength) {
            pending = null;
            pendingOffset = 0;
          }
          callbacks.onChunk(slice, false);
        }

        if (closed || cancelled) return;

        // 2. If EOF was already observed once pending drained, finalize cleanly.
        if (eofReached && pending === null) {
          callbacks.onChunk(EMPTY_U8, true);
          finish(HttpStatus.Ok);
          return;
        }

        // 3. Hard backpressure gate: never read while credits == 0 or pending bytes remain.
        if (credits <= 0 || pending !== null) {
          if (pumpRequested && credits > 0) continue;
          return;
        }

        // 4. Bodyless responses (HEAD / 204 / 304 / null body) emit EOF once credits > 0.
        if (noBody || !reader) {
          eofReached = true;
          callbacks.onChunk(EMPTY_U8, true);
          finish(HttpStatus.Ok);
          return;
        }

        // 5. Pull next chunk from ReadableStreamDefaultReader.
        const step = await reader.read();
        if (closed || cancelled) return;
        if (step.done) {
          eofReached = true;
          callbacks.onChunk(EMPTY_U8, true);
          finish(HttpStatus.Ok);
          return;
        }
        const value = step.value;
        if (!value || value.byteLength === 0) {
          continue;
        }

        if (value.byteLength <= credits) {
          credits -= value.byteLength;
          totalDecodedBytes += value.byteLength;
          callbacks.onChunk(value, false);
        } else {
          const take = credits;
          const headSlice = value.subarray(0, take);
          pending = value;
          pendingOffset = take;
          credits = 0;
          totalDecodedBytes += take;
          callbacks.onChunk(headSlice, false);
        }
      }
    } catch (err) {
      if (closed) return;
      if (isHttpStatusError(err)) {
        finish(/** @type {{ code: number }} */ (err).code);
      } else if (timedOut) {
        finish(HttpStatus.IoError);
      } else if (cancelled || ac.signal.aborted) {
        finish(HttpStatus.Cancelled);
      } else {
        finish(HttpStatus.IoError);
      }
    } finally {
      pumping = false;
      if (pumpRequested && !closed && !cancelled && headReady && credits > 0) {
        void pump();
      }
    }
  };

  const startLimit = () => {
    timer = startTimer(() => {
      timedOut = true;
      try {
        ac.abort('timeout');
      } catch {
        // ignore
      }
      finish(HttpStatus.IoError);
    }, built.timeoutMs);
  };
  // A pushed body takes as long as its producer needs, so by default the wait for the response
  // starts when the body has been sent.
  const limitsBody = Boolean(req.timeoutMs && req.timeoutMs > 0);
  if (limitsBody || !isPushUpload) startLimit();

  void (async () => {
    try {
      const res = await fetchImpl(built.targetUrl, built.init);
      if (closed || cancelled) {
        try {
          await res.body?.cancel();
        } catch {
          // ignore
        }
        return;
      }

      // Without an explicit limit only the wait for the response head is timed: the body of an
      // event stream may stay open indefinitely.
      if (!limitsBody) clearTimer();

      finalUrl = res.url || built.targetUrl;
      /** @type {HttpHeader[]} */
      const respHeaders = [];
      if (res.headers && typeof res.headers.forEach === 'function') {
        res.headers.forEach((value, name) => {
          respHeaders.push({ name, value });
        });
      }

      const initialMetrics = extractResourceTimingMetrics({
        requestUrl: built.targetUrl,
        finalUrl,
        startMs,
        endMs: now(),
        decodedBytes: 0,
        requestWireBytes: built.requestWireBytes + uploadBytesSent,
        perf,
      });

      const isOpaqueRedirect = built.maxRedirects === 0 && res.type === 'opaqueredirect';
      const status = isOpaqueRedirect ? res.status || 302 : res.status;

      headReady = true;
      callbacks.onHead({
        status,
        headers: isOpaqueRedirect ? [] : respHeaders,
        finalUrl,
        protocol: initialMetrics.protocol,
      });

      if (closed || cancelled) {
        try {
          await res.body?.cancel();
        } catch {
          // ignore
        }
        return;
      }

      if (
        isOpaqueRedirect ||
        built.method === 'HEAD' ||
        res.status === 204 ||
        res.status === 304 ||
        !res.body ||
        typeof res.body.getReader !== 'function'
      ) {
        try {
          await res.body?.cancel();
        } catch {
          // ignore
        }
        noBody = true;
      } else {
        reader = res.body.getReader();
      }

      if (credits > 0) {
        void pump();
      }
    } catch (err) {
      if (closed) return;
      if (isHttpStatusError(err)) {
        finish(/** @type {{ code: number }} */ (err).code);
      } else if (timedOut) {
        finish(HttpStatus.IoError);
      } else if (cancelled || ac.signal.aborted) {
        finish(HttpStatus.Cancelled);
      } else {
        finish(HttpStatus.IoError);
      }
    }
  })();

  return {
    grantReadCredits(additionalBytes) {
      if (closed || cancelled) return;
      const add = Math.max(0, Math.trunc(Number(additionalBytes)));
      if (add === 0) return;
      credits = Math.min(Number.MAX_SAFE_INTEGER, credits + add);
      if (headReady) {
        void pump();
      }
    },
    async writeChunk(data, eof) {
      if (!isPushUpload || !uploadController) {
        throw httpStatusError(HttpStatus.InvalidArg, 'stream was not opened with HttpBodySource::Stream');
      }
      if (closed || cancelled || uploadClosed) {
        throw httpStatusError(HttpStatus.Cancelled, 'upload stream is closed');
      }
      if (data && data.byteLength > 0) {
        uploadBytesSent += data.byteLength;
        uploadController.enqueue(new Uint8Array(data));
      }
      if (eof) {
        uploadClosed = true;
        uploadController.close();
        if (!limitsBody && !headReady) startLimit();
      }
    },
    cancel() {
      if (closed) return;
      cancelled = true;
      clearTimer();
      try {
        ac.abort('cancelled');
      } catch {
        // ignore
      }
      finish(HttpStatus.Cancelled);
    },
    done,
  };
}
