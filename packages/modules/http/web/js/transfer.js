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
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { attachBackgroundFetch, decodeFetchId, encodeFetchId, isFinished, newEntry } from './background.js';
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
 *   completedBytes: Uint8Array | null,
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
 *   get: (id: string) => Promise<BackgroundFetchRegistrationLike | undefined>,
 *   getIds: () => Promise<string[]>,
 * }} BackgroundFetchManagerLike
 * @typedef {{ backgroundFetch?: BackgroundFetchManagerLike }} ServiceWorkerRegistrationLike
 * @typedef {{
 *   ready?: Promise<ServiceWorkerRegistrationLike>,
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
    this.serviceWorker =
      options.serviceWorker === undefined
        ? /** @type {ServiceWorkerContainerLike | null} */ (globalThis.navigator?.serviceWorker ?? null)
        : options.serviceWorker;
    this.perfImpl = options.perfImpl === undefined ? globalThis.performance : options.perfImpl;
    this.nowFn = options.nowFn ?? (() => Date.now());
    this.cryptoImpl = options.cryptoImpl === undefined ? globalThis.crypto : options.cryptoImpl;

    /** @type {Map<string, TransferEntry>} */
    this.transfers = new Map();
    /** @type {Map<string, { chunks: Uint8Array[], bytesWritten: number }>} */
    this.partials = new Map();
    this._bgFetchAvailable = false;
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

  /**
   * @param {bigint} sessionId
   * @returns {{ credentials: 'omit' } | null}
   */
  _webOptions(sessionId) {
    return this.sessions.get(sessionId)?.omitCredentials ? { credentials: 'omit' } : null;
  }

  /**
   * Hands a transfer over to the browser. Returns whether the browser took it.
   *
   * Chrome follows redirects of a background fetch in spite of `redirect: 'error'`, and sends the
   * target every header. Keep any transfer that needs a hop checked or a header stripped in the page.
   * @param {BackgroundFetchManagerLike} bg
   * @param {bigint} sessionId
   * @param {import('./background.js').BackgroundPlan} plan
   * @param {RequestInit} init
   * @param {BrowserBackgroundOptions} [options]
   */
  async _fetchInBackground(bg, sessionId, plan, init, options) {
    const session = this.sessions.get(sessionId);
    if (this.schemePolicy(sessionId) !== 'HttpAndHttps' || session?.redirectPolicy != null) return false;
    /** @type {BackgroundFetchRegistrationLike} */
    let bgReg;
    try {
      // A Request has already discarded forbidden headers such as Cookie.
      const headers = init.headers instanceof Headers ? init.headers : new Headers(init.headers);
      if (NvHttpPolicy.originBoundHeaders.some((name) => headers.has(name))) return false;
      const request = new Request(plan.url, { ...init, headers, redirect: 'error' });
      const id = encodeFetchId(session?.backgroundId ?? null, plan);
      bgReg = await bg.fetch(id, [request], { title: options?.notificationTitle || plan.transferId });
    } catch {
      return false;
    }
    attachBackgroundFetch(this, sessionId, plan, bgReg);
    return true;
  }

  hasBackgroundFetch() {
    return this._bgFetchAvailable;
  }

  /**
   * Re-attaches active Service Worker Background Fetch registrations via `getIds()`.
   * @param {bigint} sessionId
   * @returns {Promise<BrowserTransferInfo[]>}
   */
  async syncBackgroundTransfers(sessionId) {
    const session = this.sessions.get(sessionId);
    const backgroundId = session?.backgroundId;
    const bg = await this.resolveBackgroundFetch();
    if (!bg || backgroundId == null || this.sessions.get(sessionId) !== session) return this.listTransfers(sessionId);
    try {
      for (const fetchId of await bg.getIds()) {
        if (this.sessions.get(sessionId) !== session) break;
        const plan = decodeFetchId(backgroundId, fetchId);
        if (!plan || this.transfers.has(plan.transferId)) continue;
        const reg = await bg.get(fetchId);
        if (this.sessions.get(sessionId) !== session) break;
        if (reg && !this.transfers.has(plan.transferId)) attachBackgroundFetch(this, sessionId, plan, reg);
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
    let id;
    do {
      id = prefix + '-' + randomWord().toString(16).padStart(16, '0') + randomWord().toString(16).padStart(16, '0');
    } while (this.transfers.has(id));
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
    this.transfers.set(transferId, entry);
    this._setState(transferId, TransferStateCode.Queued);

    entry.donePromise = (async () => {
      if (mode?.tag === 'Background' && resumeFrom === 0) {
        const bg = await this.resolveBackgroundFetch();
        if (bg && !entry.cancelled && !entry.pausing) {
          const fields = headers.map((h) => /** @type {[string, string]} */ ([h.name, h.value]));
          const init = { method: plan.method, headers: fields, ...plan.webOptions };
          if (await this._fetchInBackground(bg, sessionId, { ...plan, isUpload: false }, init, mode.value)) return;
        }
      }
      await runForegroundDownload(this._runnerHost(), entry, plan, ac);
    })();
    return transferId;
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
    this.transfers.set(transferId, entry);
    this._setState(transferId, TransferStateCode.Queued);

    entry.donePromise = (async () => {
      if (req.mode?.tag === 'Background') {
        const bg = await this.resolveBackgroundFetch();
        const plan = { transferId, url: targetUrl, isUpload: true, destPath: null, expectedSha256: null };
        if (bg && !entry.cancelled && await this._fetchInBackground(bg, sessionId, plan, built.init, req.mode.value)) return;
      }
      await runForegroundUpload(
        this._runnerHost(),
        entry,
        {
          transferId,
          ...built,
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
    if (entry.info.isUpload) throw httpStatusError(HttpStatus.Unsupported, 'uploads cannot be paused');
    if (isFinished(entry.info.state)) return null;
    if (!entry.bgReg && entry.info.state !== TransferStateCode.Paused) {
      entry.pausing = true;
      try { entry.abortController?.abort('pause'); } catch { /* ignore */ }
      await entry.donePromise;
      entry.pausing = false;
      if (isFinished(entry.info.state)) return null;
    }
    // The browser may only just have taken the download over.
    if (entry.bgReg) throw httpStatusError(HttpStatus.Unsupported, 'the browser cannot pause a background fetch');
    return entry.resumeToken;
  }

  /** @param {string} transferId */
  cancelTransfer(transferId) {
    const entry = this.transfers.get(transferId);
    if (!entry) throw httpStatusError(HttpStatus.NotFound, `unknown transfer '${transferId}'`);
    if (isFinished(entry.info.state)) return;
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
    this.sessions.delete(sessionId);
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
