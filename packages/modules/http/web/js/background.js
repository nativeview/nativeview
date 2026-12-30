// @ts-check
/** Transfers that the browser carries on its own (Background Fetch). */

import { observeOutcome, retainResponse } from './sw.js';
import { registrationKey } from './plan.js';
import { checksumProblem } from './foreground.js';
import { cancelQuiet, checkedUrl } from './transport.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { TransferStateCode } from './resume.js';

// Only a vanished registration can leave us probing a record without
// a terminal result. A confirmed response has no metadata deadline.
const RECORD_PROBE_MS = 1_000;
const RECHECK_DELAYS_MS = [50, 150, 450];

/** @param {number} state */
export const isFinished = (state) =>
  state === TransferStateCode.Completed ||
  state === TransferStateCode.Failed ||
  state === TransferStateCode.Cancelled;

/**
 * @typedef {import('./transfer.js').BackgroundFetchRegistrationLike} BackgroundFetchRegistrationLike
 * @typedef {(entry: import('./transfer.js').TransferEntry) => Promise<void>} HoldResponse
 */

/**
 * The record of a new transfer.
 * @param {Pick<import('./transfer.js').BrowserTransferInfo, 'transferId' | 'sessionId' | 'url' | 'isUpload' | 'destPath'>
 *   & Partial<import('./transfer.js').BrowserTransferInfo>} info
 * @param {Partial<import('./transfer.js').TransferEntry>} [own]
 * @returns {import('./transfer.js').TransferEntry}
 */
export function newEntry(info, own) {
  return {
    info: {
      state: TransferStateCode.Queued, bytesTransferred: 0n, totalBytes: null, statusCode: null, errorMessage: null, ...info,
    },
    partialKey: null,
    abortController: null,
    bgReg: null,
    pausing: false,
    cancelled: false,
    donePromise: Promise.resolve(),
    resumeToken: null,
    lastEmitMs: -1,
    lastEmitBytes: 0,
    completedBytes: null,
    ...own,
  };
}

/**
 * A finished fetch can no longer be aborted. Only a live registration can
 * block its replacement. An unreadable store still cannot authorize a POST.
 * @param {import('./transfer.js').BackgroundFetchManagerLike} bg
 * @param {BackgroundFetchRegistrationLike} reg
 * @returns {Promise<string | false>}
 */
export async function abortRegistration(bg, reg) {
  try {
    if (await reg.abort()) return reg.id;
  } catch {
    // As with false, the browser may already have removed the registration.
  }
  return (await bg.get(reg.id))?.result === '' ? false : reg.id;
}

/**
 * Keep a successful abort's exact browser ID until the opening snapshot expires.
 * Restarts share the creation key even when the new plan has a different URL.
 * @param {import('./transfer.js').BrowserTransferManager} manager
 * @param {bigint} sessionId
 * @param {string} key
 * @param {boolean} explicit
 * @param {() => Promise<string | false | undefined>} abort
 */
export function trackAbort(manager, sessionId, key, explicit, abort) {
  const pending = manager._pendingAborts;
  const restoring = manager._restores.get(sessionId)?.pending;
  const done = abort().catch(/** @returns {false} */ () => false);
  pending.set(key, { done, explicit });
  void Promise.allSettled([done, restoring]).then(() => {
    if (pending.get(key)?.done === done) pending.delete(key);
  });
  return done;
}

/**
 * Hold the reader through lookup and submission, then hand it to the attached
 * entry. A pause can interrupt a lookup but cannot undo a submitted fetch.
 * @template T
 * @param {string} id
 * @param {(hold: HoldResponse) => Promise<T>} read
 * @param {AbortSignal} [signal]
 */
export async function withResponse(id, read, signal) {
  const { release, released } = await retainResponse(id, signal);
  /** @type {import('./transfer.js').TransferEntry | undefined} */
  let owner;
  const interrupt = () => { if (!owner) release(); };
  signal?.addEventListener('abort', interrupt, { once: true });
  try {
    signal?.throwIfAborted();
    return await read((entry) => {
      owner = entry;
      entry.releaseResponse = release;
      return released;
    });
  } finally {
    signal?.removeEventListener('abort', interrupt);
    if (!owner?.bgReg || owner.releaseResponse !== release) {
      if (owner?.releaseResponse === release) owner.releaseResponse = undefined;
      release();
    }
  }
}

/**
 * A retired handle can miss final progress entirely. Its record may reject,
 * disappear or stay pending forever after an abort or network error. Race the
 * worker's verdict against the record, bounding only metadata readiness, never
 * the response body. A late response still belongs to us and must be discarded.
 * @param {BackgroundFetchRegistrationLike} reg
 * @param {Promise<void>} released
 * @param {string | undefined} reason
 * @returns {Promise<{response: Response, reason?: never} | {response?: never, reason: string}>}
 */
function terminalRecord(reg, released, reason) {
  return new Promise((resolve) => {
    let settled = false;
    let missing = false;
    const unavailable = 'the browser no longer has the response';
    /** @param {Response} [response] */
    const finish = (response) => {
      if (settled) {
        cancelQuiet(response?.body);
        return;
      }
      settled = true;
      clearTimeout(timer);
      close?.();
      resolve(response ? { response } : { reason: reason || unavailable });
    };
    const timer = reason === undefined ? setTimeout(finish, RECORD_PROBE_MS) : undefined;
    const close = reason === undefined ? observeOutcome(reg.id, (outcome) => {
      reason = outcome;
      if (missing || (reason && reason !== 'bad-status')) finish();
    }) : undefined;
    void released.then(() => finish());
    const read = async () => {
      const [record] = (await reg.matchAll?.()) ?? [];
      return record?.responseReady;
    };
    const absent = () => {
      missing = true;
      if (reason !== undefined) finish();
    };
    void read().then((response) => response ? finish(response) : absent(), absent);
  });
}

/**
 * Follows a background fetch, and takes over its content when it has succeeded.
 * @param {import('./transfer.js').BrowserTransferManager} manager
 * @param {bigint} sessionId
 * @param {import('./plan.js').BackgroundPlan} plan
 * @param {import('./transfer.js').BackgroundFetchManagerLike} bg
 * @param {BackgroundFetchRegistrationLike} bgReg
 * @param {HoldResponse} hold
 */
export function attachBackgroundFetch(manager, sessionId, plan, bg, bgReg, hold) {
  const { transferId, url, isUpload, destPath, expectedSha256 } = plan;
  const policy = manager.schemePolicy(sessionId);
  const bytes = isUpload ? bgReg.uploaded : bgReg.downloaded;
  const total = isUpload ? bgReg.uploadTotal : bgReg.downloadTotal;
  const info = {
    transferId, sessionId, url, isUpload, destPath, state: TransferStateCode.Running,
    bytesTransferred: BigInt(Math.max(0, Math.trunc(bytes || 0))),
    totalBytes: total && total > 0 ? BigInt(total) : null,
    errorMessage: null,
  };
  let entry = manager.transfers.get(transferId);
  if (!entry) {
    entry = newEntry(info);
    manager.transfers.set(transferId, entry);
  } else {
    Object.assign(entry.info, info);
  }
  const released = hold(entry);
  entry.bgReg = bgReg;

  const attached = entry;
  const key = registrationKey(manager.sessions.get(sessionId)?.backgroundId ?? null, transferId);
  attached.abortBackground = () => trackAbort(manager, sessionId, key, attached.cancelled, () => abortRegistration(bg, bgReg));
  // The browser goes on reporting after a transfer was cancelled, when another may have its ID.
  const isCurrent = () => manager.transfers.get(transferId) === attached && !isFinished(attached.info.state);
  let settling = false;
  /** @param {string} reason */
  const fail = (reason) => {
    if (reason === 'aborted') manager._setState(transferId, TransferStateCode.Cancelled);
    else manager._setState(transferId, TransferStateCode.Failed, null, reason);
  };
  /** @param {string | undefined} outcome */
  const settle = async (outcome) => {
    try {
      const { response, reason } = await terminalRecord(bgReg, released, outcome);
      if (!isCurrent()) {
        cancelQuiet(response?.body);
        return;
      }
      if (!response) return fail(reason);
      try {
        checkResponse(response, url, policy);
      } catch (error) {
        cancelQuiet(response.body);
        throw error;
      }
      if (!response.ok) {
        cancelQuiet(response.body);
        manager._setState(transferId, TransferStateCode.Failed, response.status, `HTTP ${response.status}`);
        return;
      }
      const bytes = new Uint8Array(await response.arrayBuffer());
      if (!isCurrent()) return;
      const problem = await checksumProblem(manager.cryptoImpl, bytes, expectedSha256);
      if (!isCurrent()) return;
      if (problem) {
        manager._setState(transferId, TransferStateCode.Failed, response.status, problem);
        return;
      }
      if (!isUpload) attached.completedBytes = bytes;
      manager._setState(transferId, TransferStateCode.Completed, response.status);
    } catch (err) {
      if (!isCurrent()) return;
      manager._setState(transferId, TransferStateCode.Failed, null, err instanceof Error ? err.message : String(err));
    }
  };

  /** @type {(() => void) | undefined} */
  let stopChecking;
  /** @param {string} [outcome] The worker can report a result before final progress. */
  const finish = (outcome) => {
    if (!isCurrent()) return;
    stopChecking?.();
    // Final progress can catch up while a stale handle is probing its record.
    const reason = bgReg.result === 'success' ? '' : bgReg.result === 'failure'
      ? bgReg.failureReason || 'background fetch failed' : outcome;
    if (reason && reason !== 'bad-status') {
      fail(reason);
    } else if (!settling) {
      settling = true;
      attached.donePromise = settle(reason);
    }
  };

  const onBgProgress = () => {
    if (!isCurrent()) return;
    const currentBytes = isUpload ? Number(bgReg.uploaded ?? 0) : Number(bgReg.downloaded ?? 0);
    const currentTotal = isUpload
      ? bgReg.uploadTotal && bgReg.uploadTotal > 0 ? bgReg.uploadTotal : null
      : bgReg.downloadTotal > 0 ? bgReg.downloadTotal : null;
    const done = bgReg.result !== '';
    manager._recordProgress(transferId, currentBytes, currentTotal, done);
    if (done) finish();
  };

  if (typeof bgReg.addEventListener === 'function') {
    bgReg.addEventListener('progress', onBgProgress);
  }
  if (bgReg.result !== 'failure') manager._setState(transferId, TransferStateCode.Running);
  if (bgReg.result !== '') finish();
  else if (isCurrent()) {
    // Chrome can retire the active registration between get() and listener
    // installation without updating this handle or delivering final progress.
    /** @type {Promise<void>} */
    const checked = new Promise((resolve) => {
      let attempt = 0;
      /** @type {ReturnType<typeof setTimeout> | undefined} */
      let timer;
      /** @type {(() => void) | undefined} */
      let close;
      stopChecking = () => {
        stopChecking = undefined;
        clearTimeout(timer);
        close?.();
        resolve();
      };
      void released.then(() => stopChecking?.());
      const check = async () => {
        if (!isCurrent()) return stopChecking?.();
        let active;
        try {
          active = await bg.get(bgReg.id);
        } catch {
          if (!stopChecking) return;
          if (bgReg.result !== '') return finish();
          // Store failure is not evidence of retirement. Keep the worker
          // listening even if the bounded retries exhaust their budget.
          close ??= observeOutcome(bgReg.id, finish);
          if (attempt < RECHECK_DELAYS_MS.length) timer = setTimeout(check, RECHECK_DELAYS_MS[attempt++]);
          else resolve();
          return;
        }
        if (!stopChecking) return;
        if (!active || bgReg.result !== '') finish();
        else stopChecking();
      };
      void check();
    });
    if (!settling) attached.donePromise = checked;
  }
}

/**
 * Throws unless `response` is known to come from the URL that was asked for. The browser tells
 * nobody about the hops of a background fetch, so it must not have followed any.
 * @param {Response} response
 * @param {string} url
 * @param {import('./transport.js').SchemePolicy} policy
 */
function checkResponse(response, url, policy) {
  const expected = checkedUrl(url, NvHttpPolicy.maxUrlBytes, policy).href;
  if (response.redirected || response.type === 'opaqueredirect' || response.type === 'opaque') {
    throw new Error('unobservable background redirect');
  }
  if (!response.url) {
    if (policy === 'HttpAndHttps') return;
    throw new Error('unverified background response URL');
  }
  if (checkedUrl(response.url, NvHttpPolicy.maxUrlBytes, policy).href !== expected) {
    throw new Error('unobservable background redirect');
  }
}
