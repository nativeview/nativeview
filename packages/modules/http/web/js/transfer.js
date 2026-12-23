// @ts-check
/**
 * Service Worker Background Fetch API + foreground resumable (`Range` + `If-Range`/`ETag`)
 * transfer manager for the `nativeview-http` browser leaf.
 */

import { HttpStatus, buildRequestInit, httpStatusError, validateBrowserUrl } from './request.js';
import {
  TransferStateCode,
  decodeResumeToken,
  encodeResumeToken,
  parseContentRange,
  shouldEmitTransferProgress,
} from './resume.js';
import { runForegroundDownload, runForegroundUpload } from './foreground.js';

export {
  TransferStateCode,
  decodeResumeToken,
  encodeResumeToken,
  parseContentRange,
  shouldEmitTransferProgress,
};

/**
 * @typedef {import('./request.js').HttpHeader} HttpHeader
 * @typedef {import('./request.js').BrowserBodySource} BrowserBodySource
 * @typedef {import('./metrics.js').BrowserHttpMetrics} BrowserHttpMetrics
 * @typedef {import('./metrics.js').PerformanceLike} PerformanceLike
 * @typedef {{
 *   discretionary?: boolean,
 *   earliestBeginUnixMs?: bigint | number | null,
 *   requiresUnmetered?: boolean,
 *   requiresCharging?: boolean,
 *   notificationTitle?: string | null,
 * }} BrowserBackgroundOptions
 * @typedef {{ tag: 'Foreground' } | { tag: 'Background', value: BrowserBackgroundOptions }} BrowserTransferMode
 * @typedef {{
 *   transferId?: string | null, url: string, method?: string, headers?: HttpHeader[],
 *   destPath: string, conflictPolicy?: number, expectedSha256?: Uint8Array | null,
 *   mode?: BrowserTransferMode, timeoutMs?: number,
 * }} BrowserDownloadRequest
 * @typedef {{
 *   transferId?: string | null, url: string, method?: string, headers?: HttpHeader[],
 *   body: BrowserBodySource, mode?: BrowserTransferMode, timeoutMs?: number,
 * }} BrowserUploadRequest
 * @typedef {{
 *   transferId?: string | null, resumeToken: Uint8Array, destPath?: string | null,
 *   conflictPolicy?: number, expectedSha256?: Uint8Array | null, headers?: HttpHeader[],
 *   mode?: BrowserTransferMode, timeoutMs?: number,
 * }} BrowserResumeRequest
 * @typedef {{
 *   transferId: string, sessionId: bigint, url: string, isUpload: boolean, state: number,
 *   bytesTransferred: bigint, totalBytes: bigint | null, destPath: string | null,
 *   statusCode: number | null, errorMessage: string | null,
 * }} BrowserTransferInfo
 * @typedef {{ transferId: string, bytesTransferred: bigint, totalBytes: bigint | null }} BrowserTransferProgress
 * @typedef {{
 *   transferId: string, state: number, statusCode: number | null,
 *   errorMessage: string | null, metrics: BrowserHttpMetrics | null,
 * }} BrowserTransferStateEvent
 * @typedef {{
 *   id: string, downloaded: number, downloadTotal: number, uploaded?: number, uploadTotal?: number,
 *   result: '' | 'success' | 'failure', failureReason?: string,
 *   abort: () => Promise<boolean>,
 *   addEventListener?: (type: string, listener: () => void) => void,
 * }} BackgroundFetchRegistrationLike
 * @typedef {{
 *   fetch: (id: string, requests: Array<string | Request>, options?: { title?: string, downloadTotal?: number }) => Promise<BackgroundFetchRegistrationLike>,
 *   get: (id: string) => Promise<BackgroundFetchRegistrationLike | undefined>,
 *   getIds: () => Promise<string[]>,
 * }} BackgroundFetchManagerLike
 * @typedef {{ backgroundFetch?: BackgroundFetchManagerLike }} ServiceWorkerRegistrationLike
 * @typedef {{
 *   ready?: Promise<ServiceWorkerRegistrationLike>,
 *   getRegistration?: () => Promise<ServiceWorkerRegistrationLike | undefined>,
 * }} ServiceWorkerContainerLike
 */

/**
 * Manages browser downloads and uploads with Service Worker Background Fetch delegation
 * and automatic foreground resumable (`Range` + `If-Range` / `ETag`) fallback.
 */
export class BrowserTransferManager {
  /**
   * @param {{
   *   onProgress?: (progress: BrowserTransferProgress) => void,
   *   onState?: (event: BrowserTransferStateEvent) => void,
   *   fetchImpl?: typeof globalThis.fetch,
   *   serviceWorker?: ServiceWorkerContainerLike | null,
   *   perfImpl?: PerformanceLike | null,
   *   nowFn?: () => number,
   *   cryptoImpl?: Crypto | null,
   * }} [options]
   */
  constructor(options = {}) {
    this.onProgress = options.onProgress ?? (() => {});
    this.onState = options.onState ?? (() => {});
    this.fetchImpl = options.fetchImpl ?? globalThis.fetch;
    this.serviceWorker =
      options.serviceWorker === undefined
        ? /** @type {ServiceWorkerContainerLike | null} */ (globalThis.navigator?.serviceWorker ?? null)
        : options.serviceWorker;
    this.perfImpl = options.perfImpl === undefined ? globalThis.performance : options.perfImpl;
    this.nowFn = options.nowFn ?? (() => Date.now());
    this.cryptoImpl = options.cryptoImpl === undefined ? globalThis.crypto : options.cryptoImpl;

    this.nextSeq = 1;
    /**
     * @type {Map<string, {
     *   info: BrowserTransferInfo,
     *   partialKey: string | null,
     *   abortController: AbortController | null,
     *   bgReg: BackgroundFetchRegistrationLike | null,
     *   pausing: boolean,
     *   cancelled: boolean,
     *   donePromise: Promise<void>,
     *   resumeToken: Uint8Array | null,
     *   lastEmitMs: number,
     *   lastEmitBytes: number,
     *   completedBytes: Uint8Array | null,
     * }>}
     */
    this.transfers = new Map();
    /** @type {Map<string, { chunks: Uint8Array[], bytesWritten: number }>} */
    this.partials = new Map();
    this._bgFetchAvailable = false;
  }

  /**
   * Resolves `registration.backgroundFetch` without hanging when no Service Worker is registered.
   * @returns {Promise<BackgroundFetchManagerLike | null>}
   */
  async resolveBackgroundFetch() {
    const sw = this.serviceWorker;
    if (!sw) {
      this._bgFetchAvailable = false;
      return null;
    }
    try {
      /** @type {ServiceWorkerRegistrationLike | undefined} */
      let reg;
      if (typeof sw.getRegistration === 'function') {
        reg = await sw.getRegistration();
        if (!reg) {
          this._bgFetchAvailable = false;
          return null;
        }
      } else if (sw.ready) {
        reg = await sw.ready;
      }
      const bg = reg?.backgroundFetch;
      if (bg && typeof bg.fetch === 'function' && typeof bg.getIds === 'function') {
        this._bgFetchAvailable = true;
        return bg;
      }
    } catch {
      // Service Worker unavailable in this context.
    }
    this._bgFetchAvailable = false;
    return null;
  }

  hasBackgroundFetch() {
    return this._bgFetchAvailable;
  }

  /**
   * Re-attaches active Service Worker Background Fetch registrations via `getIds()`.
   * @param {bigint} [sessionId]
   * @returns {Promise<BrowserTransferInfo[]>}
   */
  async syncBackgroundTransfers(sessionId = 0n) {
    const bg = await this.resolveBackgroundFetch();
    if (!bg) return this.listTransfers(sessionId);
    try {
      const ids = await bg.getIds();
      for (const id of ids) {
        if (this.transfers.has(id)) continue;
        const reg = await bg.get(id);
        if (reg) this._attachBackgroundRegistration(sessionId, id, '', false, null, reg, false);
      }
    } catch {
      // ignore SW query failure
    }
    return this.listTransfers(sessionId);
  }

  /** @returns {import('./foreground.js').ForegroundRunnerHost} */
  _runnerHost() {
    return {
      fetchImpl: this.fetchImpl,
      perfImpl: this.perfImpl,
      cryptoImpl: this.cryptoImpl,
      partials: this.partials,
      recordProgress: (id, bytes, total, force) => this._recordProgress(id, bytes, total, force),
      setState: (id, state, statusCode, errorMessage, metrics) =>
        this._setState(id, state, statusCode, errorMessage, metrics),
    };
  }

  /**
   * @param {string | null | undefined} supplied
   * @param {'dl' | 'ul'} prefix
   */
  _allocId(supplied, prefix) {
    if (typeof supplied === 'string' && supplied.trim().length > 0) return supplied.trim();
    const id = `${prefix}-${this.nextSeq}`;
    this.nextSeq += 1;
    return id;
  }

  /**
   * @param {string} transferId
   * @param {number} bytes
   * @param {number | null} total
   * @param {boolean} [force]
   */
  _recordProgress(transferId, bytes, total, force = false) {
    const entry = this.transfers.get(transferId);
    if (!entry) return;
    entry.info.bytesTransferred = BigInt(Math.max(0, Math.trunc(bytes)));
    if (total !== null && Number.isFinite(total)) {
      entry.info.totalBytes = BigInt(Math.max(0, Math.trunc(total)));
    }
    const nowMs = this.nowFn();
    const emit = force
      ? bytes > entry.lastEmitBytes
      : shouldEmitTransferProgress(entry.lastEmitMs, entry.lastEmitBytes, nowMs, bytes);
    if (emit) {
      entry.lastEmitMs = nowMs;
      entry.lastEmitBytes = bytes;
      this.onProgress({
        transferId,
        bytesTransferred: entry.info.bytesTransferred,
        totalBytes: entry.info.totalBytes,
      });
    }
  }

  /**
   * @param {string} transferId
   * @param {number} state
   * @param {number | null} [statusCode]
   * @param {string | null} [errorMessage]
   * @param {BrowserHttpMetrics | null} [metrics]
   */
  _setState(transferId, state, statusCode = null, errorMessage = null, metrics = null) {
    const entry = this.transfers.get(transferId);
    if (!entry) return;
    entry.info.state = state;
    if (statusCode !== null) entry.info.statusCode = statusCode;
    entry.info.errorMessage = errorMessage;
    this.onState({ transferId, state, statusCode, errorMessage, metrics });
  }

  /**
   * @param {bigint} sessionId
   * @param {string} transferId
   * @param {string} url
   * @param {boolean} isUpload
   * @param {string | null} destPath
   * @param {BackgroundFetchRegistrationLike} bgReg
   * @param {boolean} emitInitialState
   */
  _attachBackgroundRegistration(sessionId, transferId, url, isUpload, destPath, bgReg, emitInitialState) {
    const total = bgReg.downloadTotal > 0 ? bgReg.downloadTotal : null;
    const state =
      bgReg.result === 'success'
        ? TransferStateCode.Completed
        : bgReg.result === 'failure'
          ? bgReg.failureReason === 'aborted'
            ? TransferStateCode.Cancelled
            : TransferStateCode.Failed
          : TransferStateCode.Running;

    let entry = this.transfers.get(transferId);
    if (!entry) {
      entry = {
        info: {
          transferId,
          sessionId,
          url,
          isUpload,
          state,
          bytesTransferred: BigInt(Math.max(0, Math.trunc(bgReg.downloaded || 0))),
          totalBytes: total !== null ? BigInt(total) : null,
          destPath,
          statusCode: bgReg.result === 'success' ? 200 : null,
          errorMessage: bgReg.result === 'failure' ? bgReg.failureReason || 'background fetch failed' : null,
        },
        partialKey: null,
        abortController: null,
        bgReg,
        pausing: false,
        cancelled: false,
        donePromise: Promise.resolve(),
        resumeToken: null,
        lastEmitMs: -1,
        lastEmitBytes: 0,
        completedBytes: null,
      };
      this.transfers.set(transferId, entry);
    } else {
      entry.bgReg = bgReg;
    }

    const onBgProgress = () => {
      const currentBytes = isUpload ? Number(bgReg.uploaded ?? 0) : Number(bgReg.downloaded ?? 0);
      const currentTotal = isUpload
        ? bgReg.uploadTotal && bgReg.uploadTotal > 0 ? bgReg.uploadTotal : null
        : bgReg.downloadTotal > 0 ? bgReg.downloadTotal : null;
      const done = bgReg.result === 'success' || bgReg.result === 'failure';
      this._recordProgress(transferId, currentBytes, currentTotal, done);
      if (bgReg.result === 'success' && entry.info.state !== TransferStateCode.Completed) {
        this._setState(transferId, TransferStateCode.Completed, 200);
      } else if (
        bgReg.result === 'failure' &&
        entry.info.state !== TransferStateCode.Failed &&
        entry.info.state !== TransferStateCode.Cancelled
      ) {
        if (bgReg.failureReason === 'aborted') {
          this._setState(transferId, TransferStateCode.Cancelled);
        } else {
          this._setState(transferId, TransferStateCode.Failed, null, bgReg.failureReason || 'background fetch failed');
        }
      }
    };

    if (typeof bgReg.addEventListener === 'function') {
      bgReg.addEventListener('progress', onBgProgress);
    }
    if (emitInitialState) {
      this._setState(transferId, state, state === TransferStateCode.Completed ? 200 : null, entry.info.errorMessage);
    }
  }

  /**
   * @param {bigint} sessionId
   * @param {BrowserDownloadRequest} req
   * @returns {string}
   */
  startDownload(sessionId, req) {
    if (!req.destPath || req.destPath.trim().length === 0) {
      throw httpStatusError(HttpStatus.InvalidArg, 'download destPath must not be empty');
    }
    if (req.expectedSha256 && req.expectedSha256.byteLength !== 32) {
      throw httpStatusError(HttpStatus.InvalidArg, 'expectedSha256 must be 32 bytes');
    }
    const targetUrl = validateBrowserUrl(req.url);
    const transferId = this._allocId(req.transferId, 'dl');
    return this._launchDownload(sessionId, req.mode ?? { tag: 'Foreground' }, {
      transferId,
      url: targetUrl,
      method: req.method ?? 'GET',
      headers: req.headers ?? [],
      destPath: req.destPath,
      expectedSha256: req.expectedSha256 ?? null,
      timeoutMs: req.timeoutMs ?? 0,
      resumeFrom: 0,
      ifRange: null,
      priorEtag: null,
      priorLastModified: null,
      partialKey: `${req.destPath}::${transferId}`,
      initialChunks: [],
    });
  }

  /**
   * @param {bigint} sessionId
   * @param {BrowserResumeRequest} req
   * @returns {string}
   */
  resumeTransfer(sessionId, req) {
    const token = decodeResumeToken(req.resumeToken);
    if (req.expectedSha256 && req.expectedSha256.byteLength !== 32) {
      throw httpStatusError(HttpStatus.InvalidArg, 'expectedSha256 must be 32 bytes');
    }
    const targetUrl = validateBrowserUrl(token.url);
    const destPath = req.destPath && req.destPath.trim().length > 0 ? req.destPath : token.destPath;
    const transferId = this._allocId(req.transferId, 'dl');
    const saved = this.partials.get(token.partialKey);
    const resumeFrom = saved ? Math.min(token.bytesWritten, saved.bytesWritten) : token.bytesWritten;
    return this._launchDownload(sessionId, req.mode ?? { tag: 'Foreground' }, {
      transferId,
      url: targetUrl,
      method: 'GET',
      headers: req.headers ?? [],
      destPath,
      expectedSha256: req.expectedSha256 ?? null,
      timeoutMs: req.timeoutMs ?? 0,
      resumeFrom,
      ifRange: token.etag ?? token.lastModified,
      priorEtag: token.etag,
      priorLastModified: token.lastModified,
      partialKey: token.partialKey,
      initialChunks: saved ? saved.chunks.slice() : [],
    });
  }

  /**
   * @param {bigint} sessionId
   * @param {BrowserTransferMode} mode
   * @param {import('./foreground.js').ForegroundDownloadPlan} plan
   * @returns {string}
   */
  _launchDownload(sessionId, mode, plan) {
    const ac = new AbortController();
    const entry = {
      info: {
        transferId: plan.transferId,
        sessionId,
        url: plan.url,
        isUpload: false,
        state: TransferStateCode.Queued,
        bytesTransferred: BigInt(plan.resumeFrom),
        totalBytes: null,
        destPath: plan.destPath,
        statusCode: null,
        errorMessage: null,
      },
      partialKey: plan.partialKey,
      abortController: ac,
      bgReg: null,
      pausing: false,
      cancelled: false,
      donePromise: Promise.resolve(),
      resumeToken: null,
      lastEmitMs: -1,
      lastEmitBytes: plan.resumeFrom,
      completedBytes: null,
    };
    this.transfers.set(plan.transferId, entry);
    this._setState(plan.transferId, TransferStateCode.Queued);

    entry.donePromise = (async () => {
      if (mode.tag === 'Background' && plan.resumeFrom === 0) {
        const bg = await this.resolveBackgroundFetch();
        if (bg && !entry.cancelled && !entry.pausing) {
          try {
            const bgReq =
              typeof Request === 'function'
                ? new Request(plan.url, {
                    method: plan.method,
                    headers: plan.headers.map((h) => [h.name, h.value]),
                  })
                : plan.url;
            const bgReg = await bg.fetch(plan.transferId, [bgReq], {
              title: mode.value?.notificationTitle || plan.transferId,
            });
            this._attachBackgroundRegistration(
              sessionId,
              plan.transferId,
              plan.url,
              false,
              plan.destPath,
              bgReg,
              true,
            );
            return;
          } catch {
            // Fall back cleanly to foreground resumable download.
          }
        }
      }
      await runForegroundDownload(this._runnerHost(), entry, plan, ac);
    })();
    return plan.transferId;
  }

  /**
   * @param {bigint} sessionId
   * @param {BrowserUploadRequest} req
   * @returns {string}
   */
  startUpload(sessionId, req) {
    if (req.body.tag === 'Stream') {
      throw httpStatusError(HttpStatus.InvalidArg, 'startUpload does not accept Stream body source');
    }
    const targetUrl = validateBrowserUrl(req.url);
    const transferId = this._allocId(req.transferId, 'ul');
    const ac = new AbortController();
    const built = buildRequestInit(
      { method: req.method ?? 'POST', url: targetUrl, headers: req.headers ?? [], bodySource: req.body, followRedirects: true },
      ac.signal,
    );

    const entry = {
      info: {
        transferId,
        sessionId,
        url: targetUrl,
        isUpload: true,
        state: TransferStateCode.Queued,
        bytesTransferred: 0n,
        totalBytes: BigInt(built.requestWireBytes),
        destPath: null,
        statusCode: null,
        errorMessage: null,
      },
      partialKey: null,
      abortController: ac,
      bgReg: null,
      pausing: false,
      cancelled: false,
      donePromise: Promise.resolve(),
      resumeToken: null,
      lastEmitMs: -1,
      lastEmitBytes: 0,
      completedBytes: null,
    };
    this.transfers.set(transferId, entry);
    this._setState(transferId, TransferStateCode.Queued);

    entry.donePromise = (async () => {
      if (req.mode?.tag === 'Background') {
        const bg = await this.resolveBackgroundFetch();
        if (bg && !entry.cancelled) {
          try {
            const bgReq = typeof Request === 'function' ? new Request(built.targetUrl, built.init) : built.targetUrl;
            const bgReg = await bg.fetch(transferId, [bgReq], {
              title: req.mode.value?.notificationTitle || transferId,
            });
            this._attachBackgroundRegistration(sessionId, transferId, targetUrl, true, null, bgReg, true);
            return;
          } catch {
            // Fall back to foreground upload.
          }
        }
      }
      await runForegroundUpload(
        this._runnerHost(),
        entry,
        {
          transferId,
          targetUrl: built.targetUrl,
          init: built.init,
          requestWireBytes: built.requestWireBytes,
          timeoutMs: req.timeoutMs ?? 0,
        },
        ac,
      );
    })();
    return transferId;
  }

  /**
   * @param {string} transferId
   * @returns {Promise<Uint8Array | null>}
   */
  async pauseTransfer(transferId) {
    const entry = this.transfers.get(transferId);
    if (!entry) throw httpStatusError(HttpStatus.NotFound, `unknown transfer '${transferId}'`);
    if (entry.bgReg || entry.info.isUpload) return null;
    if (
      entry.info.state === TransferStateCode.Completed ||
      entry.info.state === TransferStateCode.Failed ||
      entry.info.state === TransferStateCode.Cancelled
    ) {
      return null;
    }
    if (entry.info.state === TransferStateCode.Paused) return entry.resumeToken;
    entry.pausing = true;
    try { entry.abortController?.abort('pause'); } catch { /* ignore */ }
    await entry.donePromise;
    return entry.resumeToken;
  }

  /** @param {string} transferId */
  cancelTransfer(transferId) {
    const entry = this.transfers.get(transferId);
    if (!entry) throw httpStatusError(HttpStatus.NotFound, `unknown transfer '${transferId}'`);
    entry.cancelled = true;
    entry.pausing = false;
    if (entry.partialKey) this.partials.delete(entry.partialKey);
    if (entry.bgReg) {
      void Promise.resolve(entry.bgReg.abort()).catch(() => {});
      this._setState(transferId, TransferStateCode.Cancelled);
      return;
    }
    try { entry.abortController?.abort('cancelled'); } catch { /* ignore */ }
    if (entry.info.state === TransferStateCode.Paused) {
      this._setState(transferId, TransferStateCode.Cancelled);
    }
  }

  /** @param {bigint} sessionId */
  cancelSession(sessionId) {
    for (const [id, entry] of this.transfers) {
      if (entry.info.sessionId === sessionId) {
        try { this.cancelTransfer(id); } catch { /* ignore */ }
      }
    }
  }

  cancelAll() {
    for (const id of this.transfers.keys()) {
      try { this.cancelTransfer(id); } catch { /* ignore */ }
    }
  }

  /**
   * @param {bigint} sessionId
   * @returns {BrowserTransferInfo[]}
   */
  listTransfers(sessionId) {
    /** @type {BrowserTransferInfo[]} */
    const out = [];
    for (const entry of this.transfers.values()) {
      if (entry.info.sessionId === sessionId) out.push({ ...entry.info });
    }
    return out;
  }

  /** @param {string} transferId */
  getDownloadedBytes(transferId) {
    return this.transfers.get(transferId)?.completedBytes ?? null;
  }

  /** @param {string} transferId */
  async waitForTransfer(transferId) {
    const entry = this.transfers.get(transferId);
    if (entry) await entry.donePromise;
  }
}
