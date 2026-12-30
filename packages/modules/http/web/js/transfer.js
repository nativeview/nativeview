// @ts-check
/**
 * Service Worker Background Fetch API + foreground resumable (`Range` + `If-Range`/`ETag`)
 * transfer manager for the `nativeview-http` browser leaf.
 */

import { HttpStatus, buildRequestInit, httpStatusError, startTimer, validateBrowserUrl } from './request.js';
import {
  TransferStateCode,
  decodeResumeToken,
  encodeResumeToken,
  parseContentRange,
  shouldEmitTransferProgress,
} from './resume.js';
import { clearDeadline, registerTransfer } from './registration.js';
import { backgroundPlans } from './plan.js';
import { attachBackgroundFetch, isFinished, newEntry, withResponse } from './background.js';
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
 * @typedef {import('./transport.js').SchemePolicy} SchemePolicy
 * @typedef {import('./request.js').BrowserRedirectPolicy} BrowserRedirectPolicy
 * @typedef {{ omitCredentials: boolean, backgroundId: string | null, schemePolicy?: SchemePolicy, redirectPolicy?: BrowserRedirectPolicy | null }} Session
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
 * @typedef {{
 *   info: BrowserTransferInfo, partialKey: string | null, abortController: AbortController | null,
 *   bgReg: BackgroundFetchRegistrationLike | null, pausing: boolean, cancelled: boolean,
 *   donePromise: Promise<void>, resumeToken: Uint8Array | null, lastEmitMs: number, lastEmitBytes: number,
 *   completedBytes: Uint8Array | null, deadline?: ReturnType<typeof setTimeout> | null,
 *   releaseResponse?: () => void, abortBackground?: () => void, cancelPending?: () => void, restoring?: boolean,
 * }} TransferEntry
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
 *   matchAll?: () => Promise<Array<{ responseReady: Promise<Response> }>>,
 * }} BackgroundFetchRegistrationLike
 * @typedef {{
 *   fetch: (id: string, requests: Array<string | Request>, options?: { title?: string, downloadTotal?: number }) => Promise<BackgroundFetchRegistrationLike>,
 *   get: (id: string) => Promise<BackgroundFetchRegistrationLike | null | undefined>,
 *   getIds: () => Promise<string[]>,
 * }} BackgroundFetchManagerLike
 * @typedef {{ active?: object | null, backgroundFetch?: BackgroundFetchManagerLike }} ServiceWorkerRegistrationLike
 * @typedef {{
 *   getRegistration?: () => Promise<ServiceWorkerRegistrationLike | undefined>,
 * }} ServiceWorkerContainerLike
 */

// Web Crypto fills the same scratch word for the WASM import and standalone JS transfers.
const entropy = new BigUint64Array(1);
export function randomWord() {
  return globalThis.crypto.getRandomValues(entropy)[0];
}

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
    this.serviceWorker = options.serviceWorker;
    this.perfImpl = options.perfImpl === undefined ? globalThis.performance : options.perfImpl;
    this.nowFn = options.nowFn ?? (() => Date.now());
    this.cryptoImpl = options.cryptoImpl === undefined ? globalThis.crypto : options.cryptoImpl;

    /** @type {Map<string, TransferEntry>} */
    this.transfers = new Map();
    /** @type {Map<string, { chunks: Uint8Array[], bytesWritten: number }>} */
    this.partials = new Map();
    this._bgFetchAvailable = false;
    /** @type {Map<bigint, { pending: ReturnType<BrowserTransferManager['_restore']>, controller: AbortController }>} */
    this._restores = new Map();
    /** @type {Map<string, { done: Promise<string | false | undefined>, explicit: boolean }>} */
    this._pendingAborts = new Map();
    /** @type {Map<bigint, Session>} */
    this.sessions = new Map();
  }

  /**
   * Applies the settings of a session to its transfers, and brings back those of its background
   * session.
   * @param {bigint} sessionId
   * @param {Session} settings
   */
  openSession(sessionId, settings) {
    const { backgroundId } = settings;
    if (backgroundId !== null) {
      for (const [other, { backgroundId: id }] of this.sessions) {
        if (id === backgroundId && other !== sessionId) {
          throw httpStatusError(HttpStatus.InvalidArg, "background session is already open");
        }
      }
    }
    this.sessions.set(sessionId, settings);
    if (backgroundId !== null) void this.syncBackgroundTransfers(sessionId);
  }

  /** @param {bigint} sessionId */
  schemePolicy(sessionId) {
    return this.sessions.get(sessionId)?.schemePolicy ?? 'HttpAndHttps';
  }

  /**
   * Forgets the transfers of a background session that have completed or failed.
   * @param {string} backgroundId
   */
  ackBackgroundSession(backgroundId) {
    const owner = [...this.sessions].find(([, settings]) => settings.backgroundId === backgroundId)?.[0];
    if (owner === undefined) {
      throw httpStatusError(HttpStatus.NotFound, `unknown background session '${backgroundId}'`);
    }
    for (const [id, { info }] of this.transfers) {
      const ended = info.state === TransferStateCode.Completed || info.state === TransferStateCode.Failed;
      if (info.sessionId === owner && ended) this.transfers.delete(id);
    }
  }

  /**
   * An installing worker or blocked storage cannot offer Background Fetch. Never wait for
   * serviceWorker.ready here, it may never resolve on a first visit.
   * @returns {Promise<BackgroundFetchManagerLike | null>}
   */
  async resolveBackgroundFetch() {
    try {
      const sw = this.serviceWorker === undefined
        ? /** @type {ServiceWorkerContainerLike | undefined} */ (globalThis.navigator?.serviceWorker)
        : this.serviceWorker;
      const reg = await sw?.getRegistration?.();
      const bg = reg?.active && reg.backgroundFetch;
      if (bg && typeof bg.fetch === 'function' && typeof bg.getIds === 'function') {
        this._bgFetchAvailable = true;
        return bg;
      }
    } catch {
      // The page cannot use service workers. An active store's get/getIds failures propagate separately.
    }
    this._bgFetchAvailable = false;
    return null;
  }

  /**
   * @param {bigint} sessionId
   * @returns {{ credentials: 'omit' } | null}
   */
  _webOptions(sessionId) {
    return this.sessions.get(sessionId)?.omitCredentials ? { credentials: 'omit' } : null;
  }

  /**
   * Resolve ownership before either transport sends anything, including a foreground fallback.
   * @param {TransferEntry} entry
   * @param {import('./plan.js').BackgroundPlan} plan
   * @param {RequestInit} init
   * @param {BrowserBackgroundOptions | null} options
   */
  async _fetchInBackground(entry, plan, init, options) {
    const { transferId } = entry.info;
    try {
      return await registerTransfer(this, entry, plan, init, options);
    } catch (error) {
      if (this.transfers.get(transferId) !== entry || entry.info.state !== TransferStateCode.Queued) return true;
      if (entry.pausing) return false;
      // If the store cannot be read, a second request could repeat a pending POST.
      this._setState(transferId, TransferStateCode.Failed, null, String(error));
    }
    return true;
  }

  hasBackgroundFetch() {
    return this._bgFetchAvailable;
  }

  /** @param {bigint} sessionId @param {AbortSignal} signal */
  async _restore(sessionId, signal) {
    const session = this.sessions.get(sessionId);
    const backgroundId = session?.backgroundId;
    const bg = await this.resolveBackgroundFetch();
    if (signal.aborted || !bg || backgroundId == null) return null;
    const plans = await backgroundPlans(bg, backgroundId);
    for (const [transferId, { id, plan }] of plans) {
      if (signal.aborted || this.sessions.get(sessionId) !== session) break;
      // A synchronous start owns its queued entry and reconciles it from this same snapshot.
      if (this.transfers.has(transferId)) continue;
      try {
        await withResponse(id, async (hold) => {
          const reg = await bg.get(id);
          if (reg && !signal.aborted && this.sessions.get(sessionId) === session && !this.transfers.has(transferId)) {
            attachBackgroundFetch(this, sessionId, plan, bg, reg, hold);
          }
        }, signal);
      } catch (error) {
        if (!signal.aborted) throw error;
        break;
      }
    }
    return { bg, plans };
  }

  /** @param {bigint} sessionId */
  async syncBackgroundTransfers(sessionId) {
    if (this.sessions.get(sessionId)?.backgroundId == null) return this.listTransfers(sessionId);
    let restore = this._restores.get(sessionId);
    if (!restore) {
      const controller = new AbortController();
      // Browser lookups have no abort signal. Closing the session must release
      // its snapshot consumers even if getRegistration/getIds/get never return.
      const { signal } = controller;
      /** @type {Promise<null>} */
      const closed = new Promise((resolve) => signal.addEventListener('abort', () => resolve(null), { once: true }));
      restore = { controller, pending: Promise.race([this._restore(sessionId, signal), closed]) };
      this._restores.set(sessionId, restore);
    }
    try {
      await restore.pending;
    } catch {
      // Listing is best effort. A concurrent start observes the lookup failure directly.
    } finally {
      if (this._restores.get(sessionId) === restore) this._restores.delete(sessionId);
    }
    return this.listTransfers(sessionId);
  }

  /**
   * One deadline covers both the registration lookup and the transfer itself.
   * @param {TransferEntry} entry
   * @param {number} timeoutMs
   * @param {() => Promise<void>} start
   */
  _launch(entry, timeoutMs, start) {
    const { transferId } = entry.info;
    this.transfers.set(transferId, entry);
    entry.deadline = startTimer(() => {
      if (entry.cancelled || entry.pausing || this.transfers.get(transferId) !== entry) return;
      entry.abortBackground?.();
      entry.abortController?.abort('timeout');
      // A lookup has no native abort signal, and Background Fetch has no deadline of its own.
      if (entry.info.state === TransferStateCode.Queued || entry.bgReg) {
        this._setState(transferId, TransferStateCode.Failed, null, 'timeout');
      }
    }, timeoutMs);
    this._setState(transferId, TransferStateCode.Queued);
    if (!entry.cancelled) entry.donePromise = start();
    return transferId;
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
   * @param {boolean} [mayReplacePaused]
   */
  _allocId(supplied, prefix, mayReplacePaused = false) {
    if (typeof supplied === 'string' && supplied.trim().length > 0) {
      const id = supplied.trim();
      const state = this.transfers.get(id)?.info.state;
      if (state !== undefined && !isFinished(state) && !(mayReplacePaused && state === TransferStateCode.Paused)) {
        throw httpStatusError(HttpStatus.InvalidArg, `transfer '${id}' already exists`);
      }
      return id;
    }
    // Standalone JS transfers also share the browser's registrations across page loads.
    for (let attempt = 0; attempt < 32; attempt++) {
      const id = prefix + '-' + randomWord().toString(16).padStart(16, '0') + randomWord().toString(16).padStart(16, '0');
      if (!this.transfers.has(id)) return id;
    }
    throw httpStatusError(HttpStatus.IoError, 'could not generate a unique transfer ID after 32 attempts');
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
    if (isFinished(state) || state === TransferStateCode.Paused) clearDeadline(entry);
    entry.info.state = state;
    if (statusCode !== null) entry.info.statusCode = statusCode;
    entry.info.errorMessage = errorMessage;
    try {
      this.onState({ transferId, state, statusCode, errorMessage, metrics });
    } finally {
      if (isFinished(state)) {
        entry.releaseResponse?.();
        entry.releaseResponse = undefined;
      }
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
    const targetUrl = validateBrowserUrl(req.url, this.schemePolicy(sessionId));
    const transferId = this._allocId(req.transferId, 'dl');
    return this._launchDownload(sessionId, req, {
      transferId,
      url: targetUrl,
      method: req.method ?? 'GET',
      destPath: req.destPath,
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
    const targetUrl = validateBrowserUrl(token.url, this.schemePolicy(sessionId));
    const destPath = req.destPath && req.destPath.trim().length > 0 ? req.destPath : token.destPath;
    const transferId = this._allocId(req.transferId, 'dl', true);
    // `If-Range` never matches a weak tag, and without a validator another version could follow.
    const strongEtag = token.etag && !token.etag.startsWith('W/') ? token.etag : null;
    const ifRange = strongEtag ?? token.lastModified;
    // The bytes received so far live in memory, so they are gone after a reload.
    const partial = this.partials.get(token.partialKey);
    const saved = ifRange && partial?.bytesWritten === token.bytesWritten ? partial : undefined;
    return this._launchDownload(sessionId, req, {
      transferId,
      url: targetUrl,
      method: 'GET',
      destPath,
      resumeFrom: saved ? saved.bytesWritten : 0,
      ifRange,
      priorEtag: token.etag,
      priorLastModified: token.lastModified,
      partialKey: token.partialKey,
      initialChunks: saved ? saved.chunks : [],
    });
  }

  /**
   * @param {bigint} sessionId
   * @param {BrowserDownloadRequest | BrowserResumeRequest} req
   * @param {Pick<import('./foreground.js').ForegroundDownloadPlan, 'transferId' | 'url' | 'method' | 'destPath'
   *   | 'resumeFrom' | 'ifRange' | 'priorEtag' | 'priorLastModified' | 'partialKey' | 'initialChunks'>} start
   * @returns {string}
   */
  _launchDownload(sessionId, req, start) {
    const { mode, headers = [], timeoutMs = 0, expectedSha256 = null } = req;
    if (expectedSha256 && expectedSha256.byteLength !== 32) {
      throw httpStatusError(HttpStatus.InvalidArg, 'expectedSha256 must be 32 bytes');
    }
    const plan = {
      ...start,
      headers,
      timeoutMs,
      expectedSha256,
      schemePolicy: this.schemePolicy(sessionId),
      redirectPolicyOverride: this.sessions.get(sessionId)?.redirectPolicy ?? null,
      webOptions: this._webOptions(sessionId),
    };
    const { transferId, url, destPath, partialKey, resumeFrom } = plan;
    const ac = new AbortController();
    const entry = newEntry(
      { transferId, sessionId, url, isUpload: false, destPath, bytesTransferred: BigInt(resumeFrom) },
      { partialKey, abortController: ac, lastEmitBytes: resumeFrom },
    );
    return this._launch(entry, timeoutMs, async () => {
      const options = mode?.tag === 'Background' && resumeFrom === 0 ? mode.value : null;
      if (options || this.sessions.get(sessionId)?.backgroundId != null) {
        const fields = headers.map((h) => /** @type {[string, string]} */ ([h.name, h.value]));
        const init = { method: plan.method, headers: fields, ...plan.webOptions };
        if (await this._fetchInBackground(entry, { ...plan, isUpload: false }, init, options)) return;
      }
      if (entry.info.state !== TransferStateCode.Queued) return;
      await runForegroundDownload(this._runnerHost(), entry, plan, ac);
    });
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
    const targetUrl = validateBrowserUrl(req.url, this.schemePolicy(sessionId));
    const transferId = this._allocId(req.transferId, 'ul');
    const ac = new AbortController();
    const built = buildRequestInit(
      { method: req.method ?? 'POST', url: targetUrl, headers: req.headers ?? [], bodySource: req.body,
        followRedirects: false, schemePolicy: this.schemePolicy(sessionId), webOptions: this._webOptions(sessionId) },
      ac.signal,
    );

    const entry = newEntry(
      { transferId, sessionId, url: targetUrl, isUpload: true, destPath: null, totalBytes: BigInt(built.requestWireBytes) },
      { abortController: ac },
    );
    return this._launch(entry, req.timeoutMs ?? 0, async () => {
      const options = req.mode?.tag === 'Background' ? req.mode.value : null;
      if (options || this.sessions.get(sessionId)?.backgroundId != null) {
        const plan = {
          transferId, url: targetUrl, method: built.method, isUpload: true, destPath: null, expectedSha256: null,
          timeoutMs: req.timeoutMs,
        };
        if (await this._fetchInBackground(entry, plan, built.init, options)) return;
      }
      if (entry.info.state !== TransferStateCode.Queued) return;
      await runForegroundUpload(this._runnerHost(), entry, { transferId, ...built });
    });
  }

  /**
   * @param {string} transferId
   * @returns {Promise<Uint8Array | null>}
   */
  async pauseTransfer(transferId) {
    const entry = this.transfers.get(transferId);
    if (!entry) throw httpStatusError(HttpStatus.NotFound, `unknown transfer '${transferId}'`);
    if (entry.info.isUpload) throw httpStatusError(HttpStatus.Unsupported, 'uploads cannot be paused');
    if (isFinished(entry.info.state)) return null;
    // A deadline keeps a new transfer in the page. Once the store is known
    // to be active we may be restoring a browser-owned download instead.
    const restoring = entry.restoring && (entry.deadline == null || this.hasBackgroundFetch());
    if (!entry.bgReg && !restoring && entry.info.state !== TransferStateCode.Paused) {
      entry.pausing = true;
      try { entry.abortController?.abort('pause'); } catch { /* ignore */ }
      await entry.donePromise;
      entry.pausing = false;
      if (isFinished(entry.info.state)) return null;
    }
    // The browser may only just have taken the download over.
    if (entry.bgReg || restoring) {
      throw httpStatusError(HttpStatus.Unsupported, 'the browser cannot pause a background fetch');
    }
    return entry.resumeToken;
  }

  /** @param {string} transferId */
  cancelTransfer(transferId) {
    const entry = this.transfers.get(transferId);
    if (!entry) throw httpStatusError(HttpStatus.NotFound, `unknown transfer '${transferId}'`);
    if (isFinished(entry.info.state)) {
      entry.cancelPending?.();
      entry.cancelPending = undefined;
      return;
    }
    entry.cancelled = true;
    entry.pausing = false;
    if (entry.partialKey) this.partials.delete(entry.partialKey);
    entry.abortBackground?.();
    if (entry.bgReg) {
      this._setState(transferId, TransferStateCode.Cancelled);
      return;
    }
    try { entry.abortController?.abort('cancelled'); } catch { /* ignore */ }
    if (entry.info.state === TransferStateCode.Paused || entry.info.state === TransferStateCode.Queued) {
      this._setState(transferId, TransferStateCode.Cancelled);
    }
  }

  /** @param {bigint} sessionId */
  cancelSession(sessionId) {
    this.sessions.delete(sessionId);
    this._restores.get(sessionId)?.controller.abort();
    this._restores.delete(sessionId);
    for (const [id, entry] of this.transfers) {
      if (entry.info.sessionId === sessionId && !isFinished(entry.info.state)) {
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
    if (!entry) return;
    // Attachment can hand off to a liveness check, then to the response read.
    let pending;
    do {
      pending = entry.donePromise;
      await pending;
    } while (pending !== entry.donePromise);
  }
}
