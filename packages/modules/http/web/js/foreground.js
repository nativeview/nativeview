// @ts-check
/**
 * Foreground resumable (`Range` + `If-Range`/`ETag`) download and upload runners
 * used directly for `TransferMode::Foreground` and as automatic fallback when Service
 * Worker Background Fetch is unavailable.
 */

import { buildRequestInit, startTimer } from './request.js';
import { fetchWithRedirects } from './transport.js';
import { extractResourceTimingMetrics } from './metrics.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import {
  TransferStateCode,
  bytesEqual,
  concatChunks,
  encodeResumeToken,
  parseContentRange,
} from './resume.js';

/**
 * @typedef {import('./request.js').HttpHeader} HttpHeader
 * @typedef {import('./metrics.js').BrowserHttpMetrics} BrowserHttpMetrics
 * @typedef {import('./metrics.js').PerformanceLike} PerformanceLike
 * @typedef {{
 *   transferId: string,
 *   url: string,
 *   method: string,
 *   headers: HttpHeader[],
 *   destPath: string,
 *   expectedSha256: Uint8Array | null,
 *   schemePolicy: import('./transport.js').SchemePolicy,
 *   redirectPolicyOverride: import('./request.js').BrowserRedirectPolicy | null,
 *   webOptions: { credentials: 'omit' } | null,
 *   timeoutMs: number,
 *   resumeFrom: number,
 *   ifRange: string | null,
 *   priorEtag: string | null,
 *   priorLastModified: string | null,
 *   partialKey: string,
 *   initialChunks: Uint8Array[],
 * }} ForegroundDownloadPlan
 * @typedef {{
 *   pausing: boolean,
 *   cancelled: boolean,
 *   resumeToken: Uint8Array | null,
 *   lastEmitBytes: number,
 *   completedBytes: Uint8Array | null,
 * }} TransferEntryState
 * @typedef {{
 *   fetchImpl: typeof globalThis.fetch,
 *   perfImpl: PerformanceLike | null | undefined,
 *   cryptoImpl: Crypto | null | undefined,
 *   partials: Map<string, { chunks: Uint8Array[], bytesWritten: number }>,
 *   recordProgress: (id: string, bytes: number, total: number | null, force?: boolean) => void,
 *   setState: (id: string, state: number, statusCode?: number | null, errorMessage?: string | null, metrics?: BrowserHttpMetrics | null) => void,
 * }} ForegroundRunnerHost
 */

/**
 * Returns why `bytes` do not have the expected checksum, or `null` when they do.
 * @param {Crypto | null | undefined} cryptoImpl
 * @param {Uint8Array<ArrayBuffer>} bytes
 * @param {Uint8Array | null} expected
 */
export async function checksumProblem(cryptoImpl, bytes, expected) {
  if (!expected) return null;
  if (!cryptoImpl?.subtle) return 'crypto.subtle unavailable';
  const digest = new Uint8Array(await cryptoImpl.subtle.digest('SHA-256', bytes));
  return bytesEqual(digest, expected) ? null : 'SHA-256 integrity mismatch';
}

/**
 * Executes a foreground resumable download with `Range` / `If-Range`, `206` vs `200` restart,
 * optional SHA-256 verification, and pause/cancel handling.
 * @param {ForegroundRunnerHost} host
 * @param {TransferEntryState} entry
 * @param {ForegroundDownloadPlan} plan
 * @param {AbortController} ac
 */
export async function runForegroundDownload(host, entry, plan, ac) {
  if (entry.cancelled) {
    host.setState(plan.transferId, TransferStateCode.Cancelled);
    return;
  }
  if (typeof host.fetchImpl !== 'function') {
    host.setState(plan.transferId, TransferStateCode.Failed, null, 'fetch is unavailable');
    return;
  }

  const perf = host.perfImpl;
  const nowPerf = () => (typeof perf?.now === 'function' ? perf.now() : Date.now());
  const startMs = nowPerf();
  let etag = plan.priorEtag;
  let lastModified = plan.priorLastModified;
  let bytesWritten = plan.resumeFrom;
  /** @type {Uint8Array[]} */
  let chunks = plan.initialChunks.slice();
  /** @type {number | null} */
  let totalBytes = null;
  /** @type {number | null} */
  let statusCode = null;
  let finalUrl = plan.url;
  let timer = /** @type {ReturnType<typeof setTimeout> | null} */ (null);

  timer = startTimer(() => {
    try { ac.abort('timeout'); } catch { /* ignore */ }
  }, plan.timeoutMs);
  // A server that stops sending must not keep the transfer running forever.
  let idleTimer = /** @type {ReturnType<typeof setTimeout> | null} */ (null);
  const progressed = () => {
    if (idleTimer !== null) clearTimeout(idleTimer);
    idleTimer = setTimeout(() => {
      try { ac.abort('timeout'); } catch { /* ignore */ }
    }, NvHttpPolicy.transferIdleTimeoutMs);
  };

  const savePaused = () => {
    host.partials.set(plan.partialKey, { chunks, bytesWritten });
    entry.resumeToken = encodeResumeToken({
      v: 1,
      url: plan.url,
      etag,
      lastModified,
      bytesWritten,
      destPath: plan.destPath,
      totalBytes,
      partialKey: plan.partialKey,
    });
    host.setState(plan.transferId, TransferStateCode.Paused, statusCode);
  };

  try {
    host.setState(plan.transferId, TransferStateCode.Running);
    const reqHeaders = plan.headers.filter((h) => {
      const lower = h.name.toLowerCase();
      return lower !== 'range' && lower !== 'if-range';
    });
    if (plan.resumeFrom > 0) {
      reqHeaders.push({ name: 'Range', value: `bytes=${plan.resumeFrom}-` });
      if (plan.ifRange) reqHeaders.push({ name: 'If-Range', value: plan.ifRange });
    }
    const built = buildRequestInit(
      { ...plan, headers: reqHeaders, followRedirects: true },
      ac.signal,
    );

    progressed();
    const { res, finalUrl: resolved } = await fetchWithRedirects(built, host.fetchImpl, progressed);
    statusCode = res.status;
    finalUrl = resolved;

    if (res.status === 206) {
      const range = parseContentRange(res.headers?.get('content-range'));
      if (range === null || range.start !== bytesWritten) {
        try { await res.body?.cancel(); } catch { /* ignore */ }
        throw new Error(`HTTP 206 Content-Range does not continue at byte ${bytesWritten}`);
      }
      const answered = res.headers?.get('etag');
      if (plan.priorEtag && answered && answered !== plan.priorEtag) {
        try { await res.body?.cancel(); } catch { /* ignore */ }
        throw new Error('HTTP 206 belongs to another version of the file');
      }
      totalBytes = range.total;
    } else if (res.status === 200) {
      if (plan.resumeFrom > 0) {
        chunks = [];
        bytesWritten = 0;
        entry.lastEmitBytes = 0;
      }
      const cl = res.headers?.get('content-length');
      if (cl !== null && cl !== undefined) {
        const n = Number(cl);
        if (Number.isFinite(n) && n >= 0) totalBytes = Math.trunc(n);
      }
    } else if (res.status < 200 || res.status >= 300) {
      try { await res.body?.cancel(); } catch { /* ignore */ }
      host.setState(plan.transferId, TransferStateCode.Failed, res.status, `HTTP ${res.status}`);
      return;
    }

    etag = res.headers?.get('etag') || etag;
    lastModified = res.headers?.get('last-modified') || lastModified;

    if (res.body && typeof res.body.getReader === 'function') {
      const reader = res.body.getReader();
      for (;;) {
        if (entry.pausing || entry.cancelled) {
          try { await reader.cancel(); } catch { /* ignore */ }
          break;
        }
        const { done, value } = await reader.read();
        progressed();
        if (done) break;
        if (!value || value.byteLength === 0) continue;
        chunks.push(value);
        bytesWritten += value.byteLength;
        host.recordProgress(plan.transferId, bytesWritten, totalBytes, false);
      }
    } else {
      const u8 = new Uint8Array(await res.arrayBuffer());
      if (u8.byteLength > 0) {
        chunks.push(u8);
        bytesWritten += u8.byteLength;
        host.recordProgress(plan.transferId, bytesWritten, totalBytes ?? bytesWritten, false);
      }
    }

    if (entry.cancelled) {
      host.partials.delete(plan.partialKey);
      host.setState(plan.transferId, TransferStateCode.Cancelled, statusCode);
      return;
    }
    if (entry.pausing) {
      savePaused();
      return;
    }

    // A server may answer a range request with less than was asked for. `Content-Length` counts
    // encoded bytes, so only a range total can be compared with what was received.
    if (statusCode === 206 && totalBytes !== null && bytesWritten !== totalBytes) {
      throw new Error(`download ended after ${bytesWritten} of ${totalBytes} bytes`);
    }

    const fullBytes = concatChunks(chunks, bytesWritten);
    const mismatch = await checksumProblem(host.cryptoImpl, fullBytes, plan.expectedSha256);
    if (mismatch) {
      host.partials.delete(plan.partialKey);
      host.setState(plan.transferId, TransferStateCode.Failed, statusCode, mismatch);
      return;
    }

    host.partials.delete(plan.partialKey);
    entry.completedBytes = fullBytes;
    host.recordProgress(plan.transferId, bytesWritten, totalBytes ?? bytesWritten, true);
    const metrics = extractResourceTimingMetrics({
      requestUrl: plan.url,
      finalUrl,
      startMs,
      endMs: nowPerf(),
      decodedBytes: bytesWritten,
      requestWireBytes: 0,
      perf,
    });
    host.setState(plan.transferId, TransferStateCode.Completed, statusCode, null, metrics);
  } catch (err) {
    if (entry.cancelled) {
      host.partials.delete(plan.partialKey);
      host.setState(plan.transferId, TransferStateCode.Cancelled, statusCode);
    } else if (entry.pausing) {
      savePaused();
    } else {
      host.setState(
        plan.transferId,
        TransferStateCode.Failed,
        statusCode,
        err instanceof Error ? err.message : String(err),
      );
    }
  } finally {
    if (timer !== null) clearTimeout(timer);
    if (idleTimer !== null) clearTimeout(idleTimer);
  }
}

/**
 * Executes a foreground upload (`Bytes` or `Multipart`) with progress and metrics reporting.
 * @param {ForegroundRunnerHost} host
 * @param {TransferEntryState} entry
 * @param {ReturnType<typeof buildRequestInit> & { transferId: string }} plan
 * @param {AbortController} ac
 */
export async function runForegroundUpload(host, entry, plan, ac) {
  if (entry.cancelled) {
    host.setState(plan.transferId, TransferStateCode.Cancelled);
    return;
  }
  if (typeof host.fetchImpl !== 'function') {
    host.setState(plan.transferId, TransferStateCode.Failed, null, 'fetch is unavailable');
    return;
  }

  const perf = host.perfImpl;
  const nowPerf = () => (typeof perf?.now === 'function' ? perf.now() : Date.now());
  const startMs = nowPerf();

  host.setState(plan.transferId, TransferStateCode.Running);
  // `fetch` reports no upload progress, so a stalled upload is only bounded by `timeoutMs`.
  let timer = /** @type {ReturnType<typeof setTimeout> | null} */ (null);
  timer = startTimer(() => {
    try { ac.abort('timeout'); } catch { /* ignore */ }
  }, plan.timeoutMs);

  try {
    const { res, finalUrl } = await fetchWithRedirects(plan, host.fetchImpl);
    const respBuf = await res.arrayBuffer();
    if (entry.cancelled) {
      host.setState(plan.transferId, TransferStateCode.Cancelled, res.status);
      return;
    }
    host.recordProgress(plan.transferId, plan.requestWireBytes, plan.requestWireBytes, true);
    const metrics = extractResourceTimingMetrics({
      requestUrl: plan.targetUrl,
      finalUrl,
      startMs,
      endMs: nowPerf(),
      decodedBytes: respBuf.byteLength,
      requestWireBytes: plan.requestWireBytes,
      perf,
    });
    if (res.status >= 200 && res.status < 300) {
      host.setState(plan.transferId, TransferStateCode.Completed, res.status, null, metrics);
    } else {
      host.setState(plan.transferId, TransferStateCode.Failed, res.status, `HTTP ${res.status}`, metrics);
    }
  } catch (err) {
    if (entry.cancelled) {
      host.setState(plan.transferId, TransferStateCode.Cancelled);
    } else {
      host.setState(
        plan.transferId,
        TransferStateCode.Failed,
        null,
        err instanceof Error ? err.message : String(err),
      );
    }
  } finally {
    if (timer !== null) clearTimeout(timer);
  }
}
