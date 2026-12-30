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
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { attachBackgroundFetch, backgroundPlans, encodeFetchId, isFinished, newEntry } from './background.js';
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
    /** @type {Map<bigint, ReturnType<BrowserTransferManager['_restore']>>} */
    this._restores = new Map();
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
   * @param {boolean} [requireLookup] A capability probe can ignore a failed lookup. A start cannot.
   * @returns {Promise<BackgroundFetchManagerLike | null>}
   */
  async resolveBackgroundFetch(requireLookup = false) {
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
    } catch (error) {
      this._bgFetchAvailable = false;
      if (requireLookup) throw error;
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
   * @param {import('./background.js').BackgroundPlan} plan
   * @param {RequestInit} init
   * @param {BrowserBackgroundOptions | null} options
   */
  async _fetchInBackground(entry, plan, init, options) {
    const { sessionId, transferId } = entry.info;
    const session = this.sessions.get(sessionId);
    const backgroundId = session?.backgroundId ?? null;
    const id = encodeFetchId(backgroundId, plan);
    try {
      const pending = this._restores.get(sessionId);
      const restored = pending && await pending;
      const bg = pending ? restored?.bg : await this.resolveBackgroundFetch(true);
      if (!bg) return isFinished(entry.info.state);
      /** @param {Awaited<ReturnType<typeof backgroundPlans>>} [snapshot] */
      const reconcile = async (snapshot) => {
        const plans = snapshot ?? await backgroundPlans(bg, backgroundId);
        const previous = plans.get(transferId);
        const existing = await bg.get(previous?.id ?? id);
        if (this.transfers.get(transferId) !== entry) return true;
        if (!existing) {
          if (isFinished(entry.info.state)) return true;
          if (previous) throw new Error('background transfer ended during restore');
          return false;
        }
        if (previous && previous.id !== id && !entry.cancelled) {
          // Reject the queued start. The next state and all control calls belong to the original.
          this.onState({
            transferId, state: TransferStateCode.Failed, statusCode: null, metrics: null,
            errorMessage: `transfer '${transferId}' already exists with a different request`,
          });
        }
        attachBackgroundFetch(this, sessionId, previous?.plan ?? plan, existing);
        return true;
      };
      if (await reconcile(restored?.plans)) return true;
      // Background Fetch has no deadline. Only the page can abort at the requested time.
      if (!options || (plan.timeoutMs ?? 0) > 0 || entry.cancelled || entry.pausing) return false;
      // Chrome follows background redirects despite redirect: 'error' and sends every header.
      if (this.schemePolicy(sessionId) !== 'HttpAndHttps' || session?.redirectPolicy != null) return false;
      const headers = init.headers instanceof Headers ? init.headers : new Headers(init.headers);
      if (NvHttpPolicy.originBoundHeaders.some((name) => headers.has(name))) return false;
      const request = new Request(plan.url, { ...init, headers, redirect: 'error' });
      let reg;
      try {
        reg = await bg.fetch(id, [request], { title: options.notificationTitle || transferId });
      } catch (error) {
        // A TypeError can mean a duplicate whose registration has already finished. Only retry
        // when the browser explicitly refused delegation and no other page owns this transfer.
        if (await reconcile()) return true;
        if (entry.cancelled || entry.pausing) return false;
        if (error instanceof DOMException &&
            ['NotAllowedError', 'NotSupportedError', 'QuotaExceededError', 'SecurityError'].includes(error.name)) return false;
        throw error;
      }
      attachBackgroundFetch(this, sessionId, plan, reg);
    } catch (error) {
      if (isFinished(entry.info.state)) return true;
      // If the store cannot be read, a second request could repeat a pending POST.
      if (entry.cancelled) this._setState(transferId, TransferStateCode.Cancelled);
      else this._setState(transferId, TransferStateCode.Failed, null, String(error));
    }
    return true;
  }

  hasBackgroundFetch() {
    return this._bgFetchAvailable;
  }

  /** @param {bigint} sessionId */
  async _restore(sessionId) {
    const session = this.sessions.get(sessionId);
    const backgroundId = session?.backgroundId;
    const bg = await this.resolveBackgroundFetch(true);
    if (!bg || backgroundId == null) return null;
    const plans = await backgroundPlans(bg, backgroundId);
    for (const [transferId, { id, plan }] of plans) {
      if (this.sessions.get(sessionId) !== session) break;
      // A synchronous start owns its queued entry and reconciles it from this same snapshot.
      if (this.transfers.has(transferId)) continue;
      const reg = await bg.get(id);
      if (this.sessions.get(sessionId) !== session) break;
      if (reg && !this.transfers.has(transferId)) attachBackgroundFetch(this, sessionId, plan, reg);
    }
    return { bg, plans };
  }

  /** @param {bigint} sessionId */
  async syncBackgroundTransfers(sessionId) {
    const pending = this._restores.get(sessionId) ?? this._restore(sessionId);
    this._restores.set(sessionId, pending);
    try {
      await pending;
    } catch {
      // Listing is best effort. A concurrent start observes the lookup failure directly.
    } finally {
      if (this._restores.get(sessionId) === pending) this._restores.delete(sessionId);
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
    this._setState(transferId, TransferStateCode.Queued);
    entry.donePromise = timeoutMs > 0 ? new Promise((resolve, reject) => {
      const timer = startTimer(() => {
        if (entry.cancelled || entry.pausing) return;
        entry.abortController?.abort('timeout');
        // A service worker lookup has no abort signal. Stop waiting and ignore its late answer.
        if (entry.info.state === TransferStateCode.Queued) {
          this._setState(transferId, TransferStateCode.Failed, null, 'timeout');
          resolve();
        }
      }, timeoutMs);
      start().finally(() => { if (timer !== null) clearTimeout(timer); }).then(resolve, reject);
    }) : start();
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
    return this._launch(entry, timeoutMs, async () => {
      const options = mode?.tag === 'Background' && resumeFrom === 0 ? mode.value : null;
      if (options || this.sessions.get(sessionId)?.backgroundId != null) {
        const fields = headers.map((h) => /** @type {[string, string]} */ ([h.name, h.value]));
        const init = { method: plan.method, headers: fields, ...plan.webOptions };
        if (await this._fetchInBackground(entry, { ...plan, isUpload: false }, init, options)) return;
      }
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
    this._restores.delete(sessionId);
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
