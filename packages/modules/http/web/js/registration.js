// @ts-check
import { attachBackgroundFetch } from './background.js';
import { withWebLock } from './locks.js';
import { retainResponse } from './sw.js';
import { backgroundPlans, encodeFetchId } from './plan.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { TransferStateCode } from './resume.js';

/**
 * @typedef {import('./plan.js').BackgroundPlan} BackgroundPlan
 * @typedef {import('./transfer.js').TransferEntry} TransferEntry
 * @typedef {import('./transfer.js').BackgroundFetchManagerLike} BackgroundFetchManagerLike
 * @typedef {import('./transfer.js').BackgroundFetchRegistrationLike} BackgroundFetchRegistrationLike
 */

/** @param {TransferEntry} entry */
export function clearDeadline(entry) {
  if (entry.deadline != null) clearTimeout(entry.deadline);
  entry.deadline = null;
}

/**
 * A cancelled entry can be replaced synchronously. Keep its browser operation alive
 * independently until the exact registration has been found and its abort has settled.
 * @param {import('./transfer.js').BrowserTransferManager} manager
 * @param {string} id
 * @param {() => Promise<boolean | undefined>} abort
 */
function trackAbort(manager, id, abort) {
  const pending = manager._pendingAborts;
  const done = abort().catch(() => false).finally(() => {
    if (pending.get(id) === done) pending.delete(id);
  });
  pending.set(id, done);
}

/**
 * @param {import('./transfer.js').BrowserTransferManager} manager
 * @param {TransferEntry} entry
 */
export function abortRegistration(manager, entry) {
  const { bgReg } = entry;
  if (bgReg) trackAbort(manager, bgReg.id, async () => bgReg.abort());
  else entry.abortPending?.();
}

/**
 * Serialize *registration*, never the network transfer. The browser keys by the entire plan,
 * so two tabs can otherwise both register the same caller ID for different URLs.
 * @param {import('./transfer.js').BrowserTransferManager} manager
 * @param {TransferEntry} entry
 * @param {BackgroundPlan} plan
 * @param {RequestInit} init
 * @param {import('./transfer.js').BrowserBackgroundOptions | null} options
 * @param {Promise<{bg: BackgroundFetchManagerLike, plans: Awaited<ReturnType<typeof backgroundPlans>>} | null>} [restore]
 */
export async function registerTransfer(manager, entry, plan, init, options, restore) {
  const { sessionId, transferId } = entry.info;
  const session = manager.sessions.get(sessionId);
  const backgroundId = session?.backgroundId ?? null;
  const id = encodeFetchId(backgroundId, plan);
  const priorAbort = manager._pendingAborts.get(id);
  const store = restore ? restore.then((snapshot) => snapshot?.bg) : manager.resolveBackgroundFetch();
  /** @type {Promise<BackgroundFetchRegistrationLike | undefined> | undefined} */
  let lookup;
  let replaced = false;
  const queued = () => manager.transfers.get(transferId) === entry && manager.sessions.get(sessionId) === session &&
    !entry.cancelled && entry.info.state === TransferStateCode.Queued;

  // Cancellation and timeout own the same exact registration. A pause only interrupts
  // waiting, and can itself be followed by cancellation before submission returns.
  entry.abortPending = () => {
    const request = lookup;
    if (!request && priorAbort) return; // A cancelled restart is still waiting for its predecessor.
    trackAbort(manager, id, async () => {
      const reg = request ? await request : await (await store)?.get(id);
      if (reg?.id === id) return reg.abort();
    });
  };

  // Lookup APIs have no abort signal. Release both the caller and any acquired lock promptly.
  // Once fetch has been submitted we must account for its result before releasing ownership.
  const signal = entry.abortController?.signal;
  let submitting = false;
  /** @type {() => void} */
  let interrupt = () => {};
  /** @type {Promise<boolean>} */
  const interrupted = new Promise((resolve) => {
    interrupt = () => { if (!submitting) resolve(false); };
    signal?.addEventListener('abort', interrupt, { once: true });
    if (signal?.aborted) interrupt();
  });

  /**
   * @param {BackgroundFetchManagerLike} bg
   * @param {boolean} [refused]
   */
  const claim = async (bg, refused = false) => {
    // The opening snapshot may predate another tab's start. Look again while holding the lock.
    // After a refusal get(id) is authoritative, even if getIds() still includes an aborted ID.
    /** @type {{ id: string, plan: BackgroundPlan } | undefined} */
    let previous;
    // Keep a single promise through both reads. Ownership can change during getIds().
    lookup = (async () => {
      const exact = await bg.get(id);
      if (exact) return exact;
      previous = (await backgroundPlans(bg, backgroundId)).get(transferId);
      return previous && bg.get(previous.id);
    })();
    const existing = await lookup;
    if (!queued() || entry.pausing) return false;
    if (!existing) {
      // A registration already present when we opened the session may have just finished its POST.
      const snapshot = previous ?? (await restore)?.plans.get(transferId);
      if (!refused && snapshot && !(replaced && snapshot.id === id)) {
        throw new Error('background transfer ended during restore');
      }
      return false;
    }
    if (previous && previous.id !== id) {
      // The rejected request's deadline must never abort the original.
      clearDeadline(entry);
      manager.onState({
        transferId, state: TransferStateCode.Failed, statusCode: null, metrics: null,
        errorMessage: `transfer '${transferId}' already exists with a different request`,
      });
    }
    if (queued()) attachBackgroundFetch(manager, sessionId, previous?.plan ?? plan, existing);
    return true;
  };

  /** @param {BackgroundFetchManagerLike} bg */
  const start = async (bg) => {
    if (await Promise.race([claim(bg), interrupted])) return true;
    if (!queued() || !options || (plan.timeoutMs ?? 0) > 0 || entry.pausing) return false;
    // Chrome follows background redirects despite redirect: 'error' and sends every header.
    if (manager.schemePolicy(sessionId) !== 'HttpAndHttps' || session?.redirectPolicy != null) return false;
    const headers = init.headers instanceof Headers ? init.headers : new Headers(init.headers);
    if (NvHttpPolicy.originBoundHeaders.some((name) => headers.has(name))) return false;
    const request = new Request(plan.url, { ...init, headers, redirect: 'error' });
    let reg;
    submitting = true;
    entry.releaseResponse = retainResponse(id);
    try {
      const submitted = bg.fetch(id, [request], { title: options.notificationTitle || transferId });
      lookup = submitted;
      reg = await submitted;
    } catch {
      entry.releaseResponse?.();
      entry.releaseResponse = undefined;
      // Chrome uses TypeError for both permission denial and a duplicate. Only a successful
      // lookup that finds no owner authorizes a fallback, whatever the exception was.
      submitting = false;
      if (signal?.aborted) return false;
      return Promise.race([claim(bg, true), interrupted]);
    }
    if (queued()) attachBackgroundFetch(manager, sessionId, plan, reg);
    return true;
  };

  const run = async () => {
    const bg = await store;
    if (priorAbort) {
      const aborted = await priorAbort;
      if (aborted === false) throw new Error('could not cancel the previous background transfer');
      replaced = aborted === true;
    }
    if (!bg || !queued() || entry.pausing) return false;
    const key = 'nv-http:' + JSON.stringify([backgroundId, transferId]);
    return withWebLock(key, { signal }, () => start(bg));
  };
  try {
    return await Promise.race([run(), interrupted]);
  } finally {
    entry.abortPending = undefined;
    signal?.removeEventListener('abort', interrupt);
  }
}
