// @ts-check
/** Transfers that the browser carries on its own (Background Fetch). */

import { acknowledgeResponse } from './sw.js';
import { checksumProblem } from './foreground.js';
import { cancelQuiet, checkedUrl } from './transport.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { TransferStateCode } from './resume.js';

/** @param {number} state */
export const isFinished = (state) =>
  state === TransferStateCode.Completed ||
  state === TransferStateCode.Failed ||
  state === TransferStateCode.Cancelled;

/** @typedef {import('./transfer.js').BackgroundFetchRegistrationLike} BackgroundFetchRegistrationLike */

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
 * Follows a background fetch, and takes over its content when it has succeeded.
 * @param {import('./transfer.js').BrowserTransferManager} manager
 * @param {bigint} sessionId
 * @param {import('./plan.js').BackgroundPlan} plan
 * @param {BackgroundFetchRegistrationLike} bgReg
 */
export function attachBackgroundFetch(manager, sessionId, plan, bgReg) {
  const { transferId, url, isUpload, destPath, expectedSha256 } = plan;
  const policy = manager.schemePolicy(sessionId);
  const bytes = isUpload ? bgReg.uploaded : bgReg.downloaded;
  const total = isUpload ? bgReg.uploadTotal : bgReg.downloadTotal;
  const failed = bgReg.result === 'failure';
  const state = failed
    ? bgReg.failureReason === 'aborted' ? TransferStateCode.Cancelled : TransferStateCode.Failed
    : TransferStateCode.Running;
  const info = {
    transferId, sessionId, url, isUpload, destPath, state,
    bytesTransferred: BigInt(Math.max(0, Math.trunc(bytes || 0))),
    totalBytes: total && total > 0 ? BigInt(total) : null,
    errorMessage: failed ? bgReg.failureReason || 'background fetch failed' : null,
  };
  let entry = manager.transfers.get(transferId);
  if (!entry) {
    entry = newEntry(info);
    manager.transfers.set(transferId, entry);
  } else {
    Object.assign(entry.info, info);
  }
  entry.bgReg = bgReg;

  const attached = entry;
  // The browser goes on reporting after a transfer was cancelled, when another may have its ID.
  const isCurrent = () => manager.transfers.get(transferId) === attached && !isFinished(attached.info.state);
  let settling = false;
  const settle = async () => {
    if (settling) return;
    settling = true;
    if (bgReg.result === 'failure') {
      const reason = bgReg.failureReason || 'background fetch failed';
      if (reason === 'aborted') manager._setState(transferId, TransferStateCode.Cancelled);
      else manager._setState(transferId, TransferStateCode.Failed, null, reason);
      return;
    }
    try {
      const [record] = (await bgReg.matchAll?.()) ?? [];
      const response = await record?.responseReady;
      if (!isCurrent()) {
        cancelQuiet(response?.body);
        return;
      }
      if (!response) throw new Error('the browser no longer has the response');
      try {
        checkResponse(response, url, policy);
      } catch (error) {
        cancelQuiet(response.body);
        throw error;
      }
      const bytes = new Uint8Array(await response.arrayBuffer());
      if (!isCurrent()) return;
      const problem = response.ok
        ? await checksumProblem(manager.cryptoImpl, bytes, expectedSha256)
        : `HTTP ${response.status}`;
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
    } finally {
      acknowledgeResponse(bgReg.id);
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
    if (done && !settling && isCurrent()) attached.donePromise = settle();
  };

  if (typeof bgReg.addEventListener === 'function') {
    bgReg.addEventListener('progress', onBgProgress);
  }
  manager._setState(transferId, state, null, attached.info.errorMessage);
  if (bgReg.result === 'success' && isCurrent()) attached.donePromise = settle();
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
