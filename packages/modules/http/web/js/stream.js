// @ts-check
/**
 * Credit-gated `ReadableStream` response streaming (and push-chunk request streaming)
 * for the `nativeview-http` browser leaf.
 *
 * Backpressure invariant:
 * at most one chunk is read ahead of the credits, which finds the end of the body without them.
 * It is held back and sliced via zero-copy `.subarray()` views as `grantReadCredits()` refills
 * the window.
 */

import { NvHttpPolicy } from './nv_http_policy.generated.js';
import {
  HttpStatus,
  buildRequestInit,
  httpStatusError,
  isHttpStatusError,
} from './fetch.js';
import { extractResourceTimingMetrics } from './metrics.js';
import { idleTimer, startTimer } from './request.js';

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
 *   streamsUploads?: boolean,
 * }} BrowserStreamOptions
 * @typedef {{
 *   grantReadCredits: (additionalBytes: number) => void,
 *   writeChunk: (data: Uint8Array<ArrayBuffer>, eof: boolean) => Promise<void>,
 *   cancel: () => void,
 *   done: Promise<void>,
 * }} BrowserStreamController
 */

const EMPTY_U8 = new Uint8Array(0);

/** Bytes of a pushed body that may wait for the network before its producer has to. */
const UPLOAD_BUFFER_BYTES = 256 * 1024;

let _streamsUploads = /** @type {boolean | null} */ (null);

/**
 * Whether `fetch` sends a `ReadableStream` as it is filled. Browsers that do not would send the
 * text "[object ReadableStream]", and give themselves away by not reading `duplex`.
 */
function streamsUploads() {
  if (_streamsUploads === null) {
    let readsDuplex = false;
    try {
      const probe = new Request('https://probe.invalid/', /** @type {RequestInit} */ ({
        method: 'POST',
        body: new ReadableStream(),
        get duplex() {
          readsDuplex = true;
          return 'half';
        },
      }));
      _streamsUploads = readsDuplex && !probe.headers.has('content-type');
    } catch {
      _streamsUploads = false;
    }
  }
  return _streamsUploads;
}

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
  /** Parts of a pushed body that this browser can only send as a whole. */
  const collected =
    isPushUpload && !(options.streamsUploads ?? streamsUploads())
      ? /** @type {Uint8Array<ArrayBuffer>[]} */ ([])
      : null;
  /** @type {Array<() => void>} */
  let waitingProducers = [];
  const releaseProducers = () => {
    const waiting = waitingProducers;
    waitingProducers = [];
    for (const release of waiting) release();
  };

  if (isPushUpload) {
    if (built.method === 'GET' || built.method === 'HEAD') {
      throw httpStatusError(
        HttpStatus.InvalidArg,
        `streaming request body is not allowed for ${built.method}`,
      );
    }
    if (collected === null) {
      const uploadStream = new ReadableStream(
        {
          start(ctrl) {
            uploadController = ctrl;
          },
          pull: releaseProducers,
          cancel() {
            uploadClosed = true;
            releaseProducers();
          },
        },
        new ByteLengthQueuingStrategy({ highWaterMark: UPLOAD_BUFFER_BYTES }),
      );
      /** @type {RequestInit & { duplex?: 'half' }} */
      const streamInit = built.init;
      streamInit.body = uploadStream;
      streamInit.duplex = 'half';
    }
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
  let receivedBytes = 0;
  let tooLarge = false;
  const maxBytes = req.maxResponseBytes && req.maxResponseBytes > 0 ? req.maxResponseBytes : Infinity;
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

  const expire = () => {
    timedOut = true;
    ac.abort('timeout');
    finish(HttpStatus.IoError);
  };
  // Runs while somebody waits for the next bytes, not while the consumer has no credits left.
  const idle = idleTimer(expire, built.readTimeoutMs);

  /**
   * Emits `onClosed` at most once and cleans up resources.
   * @param {number} status
   */
  const finish = (status) => {
    if (closed) return;
    closed = true;
    clearTimer();
    idle.stop();
    releaseProducers();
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

        if (pending !== null) return;
        if (tooLarge) {
          finish(HttpStatus.IoError);
          return;
        }

        // 2. The end needs no credits, so one chunk is read ahead and held back to find it.
        if (!noBody && reader) {
          if (credits > 0) idle.reset();
          const step = await reader.read();
          idle.stop();
          if (closed || cancelled) return;
          if (!step.done) {
            const value = step.value;
            const room = maxBytes - receivedBytes;
            tooLarge = value.byteLength > room;
            pending = tooLarge ? value.subarray(0, room) : value;
            if (pending.byteLength === 0) pending = null;
            receivedBytes += pending?.byteLength ?? 0;
            continue;
          }
        }
        eofReached = true;
        callbacks.onChunk(EMPTY_U8, true);
        finish(HttpStatus.Ok);
        return;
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
    timer = startTimer(expire, built.timeoutMs);
    // The wait for the head only begins once a pushed body is complete.
    if (!headReady && (!isPushUpload || uploadClosed)) idle.reset();
  };
  // A pushed body takes as long as its producer needs, so by default the wait for the response
  // starts when the body has been sent.
  const limitsBody = Boolean(req.timeoutMs && req.timeoutMs > 0);
  if (limitsBody || !isPushUpload) startLimit();

  const run = async () => {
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
      idle.stop();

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

      void pump();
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
  };
  if (collected === null) void run();

  return {
    grantReadCredits(additionalBytes) {
      if (closed || cancelled) return;
      const add = Math.max(0, Math.trunc(Number(additionalBytes)));
      if (add === 0) return;
      credits = Math.min(Number.MAX_SAFE_INTEGER, credits + add);
      if (pumping) idle.reset();
      if (headReady) void pump();
    },
    async writeChunk(data, eof) {
      if (!isPushUpload) {
        throw httpStatusError(HttpStatus.InvalidArg, 'stream was not opened with HttpBodySource::Stream');
      }
      if (closed || cancelled || uploadClosed) {
        throw httpStatusError(HttpStatus.Cancelled, 'upload stream is closed');
      }
      if (data.byteLength > 0) {
        uploadBytesSent += data.byteLength;
        if (collected) collected.push(data);
        else uploadController?.enqueue(data);
      }
      if (eof) {
        uploadClosed = true;
        uploadController?.close();
        if (!headReady) {
          if (limitsBody) idle.reset();
          else startLimit();
        }
        if (collected) {
          built.init.body = new Blob(collected);
          void run();
        }
        return;
      }
      while (uploadController && !uploadClosed && !closed && (uploadController.desiredSize ?? 1) <= 0) {
        await new Promise((release) => waitingProducers.push(() => release(undefined)));
      }
      if (closed || cancelled) throw httpStatusError(HttpStatus.Cancelled, 'upload stream is closed');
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
