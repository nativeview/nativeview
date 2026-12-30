// @ts-check
/** Transfers that the browser carries on its own (Background Fetch). */

import { checksumProblem } from './foreground.js';
import { cancelQuiet, checkedUrl } from './transport.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { TransferStateCode } from './resume.js';

/** Separates the background session from the transfer in the ID of a background fetch. */
export const ID_SEPARATOR = '\u001f';

/** @param {number} state */
export const isFinished = (state) =>
  state === TransferStateCode.Completed ||
  state === TransferStateCode.Failed ||
  state === TransferStateCode.Cancelled;

/** @typedef {import('./transfer.js').BackgroundFetchRegistrationLike} BackgroundFetchRegistrationLike */

/**
 * Follows a background fetch, and takes over its content when it has succeeded.
 * @param {import('./transfer.js').BrowserTransferManager} manager
 * @param {bigint} sessionId
 * @param {string} transferId
 * @param {string} url
 * @param {boolean} isUpload
 * @param {string | null} destPath
 * @param {BackgroundFetchRegistrationLike} bgReg
 * @param {boolean} emitInitialState
 * @param {Uint8Array | null} [expectedSha256]
 */
export function attachBackgroundFetch(manager, sessionId, transferId, url, isUpload, destPath, bgReg, emitInitialState, expectedSha256 = null) {
  const policy = manager.schemePolicy(sessionId);
  const total = bgReg.downloadTotal > 0 ? bgReg.downloadTotal : null;
  // Success counts once the content has been taken over; `settle` reports it.
  const failed = bgReg.result === 'failure';
  const aborted = failed && bgReg.failureReason === 'aborted';
  const state = aborted
    ? TransferStateCode.Cancelled
    : failed
      ? TransferStateCode.Failed
      : TransferStateCode.Running;

  let entry = manager.transfers.get(transferId);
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
        statusCode: null,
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
    manager.transfers.set(transferId, entry);
  } else {
    entry.bgReg = bgReg;
    if (entry.cancelled) {
      void Promise.resolve(bgReg.abort()).catch(() => {});
      manager._setState(transferId, TransferStateCode.Cancelled);
      return;
    }
  }

  const attached = entry;
  let settling = false;
  const settle = async () => {
    if (settling || isFinished(attached.info.state)) return;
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
      if (attached.cancelled) {
        cancelQuiet(response?.body);
        return;
      }
      if (!response) throw new Error('the browser no longer has the response');
      try {
        const rawExpected = url || record?.request?.url || '';
        const expectedUrl = rawExpected
          ? checkedUrl(rawExpected, NvHttpPolicy.maxUrlBytes, policy, null).href
          : '';
        if (!attached.info.url && expectedUrl) attached.info.url = expectedUrl;
        if (response.redirected || response.type === 'opaqueredirect' || response.type === 'opaque') {
          throw new Error('unobservable background redirect');
        }
        const actual = response.url
          ? checkedUrl(response.url, NvHttpPolicy.maxUrlBytes, policy, null).href
          : '';
        if (expectedUrl && actual && actual !== expectedUrl) {
          throw new Error('unobservable background redirect');
        }
        if (policy !== 'HttpAndHttps' && !actual && !expectedUrl) {
          throw new Error('unverified background response URL');
        }
        if (!attached.info.url && actual) attached.info.url = actual;
      } catch (error) {
        cancelQuiet(response.body);
        throw error;
      }
      const bytes = new Uint8Array(await response.arrayBuffer());
      if (attached.cancelled) return;
      const problem = response.ok
        ? await checksumProblem(manager.cryptoImpl, bytes, expectedSha256)
        : `HTTP ${response.status}`;
      if (attached.cancelled) return;
      if (problem) {
        manager._setState(transferId, TransferStateCode.Failed, response.status, problem);
        return;
      }
      if (!isUpload) attached.completedBytes = bytes;
      manager._setState(transferId, TransferStateCode.Completed, response.status);
    } catch (err) {
      if (attached.cancelled) return;
      manager._setState(transferId, TransferStateCode.Failed, null, err instanceof Error ? err.message : String(err));
    }
  };

  const onBgProgress = () => {
    const currentBytes = isUpload ? Number(bgReg.uploaded ?? 0) : Number(bgReg.downloaded ?? 0);
    const currentTotal = isUpload
      ? bgReg.uploadTotal && bgReg.uploadTotal > 0 ? bgReg.uploadTotal : null
      : bgReg.downloadTotal > 0 ? bgReg.downloadTotal : null;
    const done = bgReg.result !== '';
    manager._recordProgress(transferId, currentBytes, currentTotal, done);
    if (done) attached.donePromise = settle();
  };

  if (typeof bgReg.addEventListener === 'function') {
    bgReg.addEventListener('progress', onBgProgress);
  }
  if (emitInitialState) {
    manager._setState(transferId, state, null, entry.info.errorMessage);
  }
  if (bgReg.result === 'success') entry.donePromise = settle();
}
