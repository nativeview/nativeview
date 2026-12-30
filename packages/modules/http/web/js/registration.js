// @ts-check
import { abortRegistration, attachBackgroundFetch, trackAbort, withResponse } from './background.js';
import { withWebLock } from './locks.js';
import { backgroundPlans, decodeFetchId, encodeFetchId, registrationKey } from './plan.js';
import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { TransferStateCode } from './resume.js';

/**
 * @typedef {import('./plan.js').BackgroundPlan} BackgroundPlan
 * @typedef {import('./background.js').HoldResponse} HoldResponse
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
 * Serialize *registration*, never the network transfer. The browser keys by the entire plan,
 * so two tabs can otherwise both register the same caller ID for different URLs.
 * @param {import('./transfer.js').BrowserTransferManager} manager
 * @param {TransferEntry} entry
 * @param {BackgroundPlan} plan
 * @param {RequestInit} init
 * @param {import('./transfer.js').BrowserBackgroundOptions | null} options
 */
export async function registerTransfer(manager, entry, plan, init, options) {
  const { sessionId, transferId } = entry.info;
  const session = manager.sessions.get(sessionId);
  const backgroundId = session?.backgroundId ?? null;
  const id = encodeFetchId(backgroundId, plan);
  const key = registrationKey(backgroundId, transferId);
  const priorAbort = manager._pendingAborts.get(key);
  const opening = manager._restores.get(sessionId);
  const restore = opening?.pending;
  // Mode chooses a new transport. Either mode may be restarting a browser-owned ID.
  entry.restoring = !!restore;
  const store = restore ? restore.then((snapshot) => {
    // A late snapshot can only narrow ownership, never undo the finally below.
    if (!snapshot?.plans.has(transferId)) entry.restoring = false;
    return snapshot?.bg;
  }) : manager.resolveBackgroundFetch();
  /** @type {Promise<BackgroundFetchRegistrationLike | null | undefined> | undefined} */
  let lookup;
  /** @type {string | undefined} */
  let replaced;
  const queued = () => manager.transfers.get(transferId) === entry && manager.sessions.get(sessionId) === session &&
    !entry.cancelled && entry.info.state === TransferStateCode.Queued;

  // The caller cancels an ID, whereas a deadline belongs only to its own request.
  /** @param {boolean} explicit @param {Promise<string | false | undefined>} [previous] */
  const cancel = (explicit, previous) => {
    const request = lookup;
    const paused = entry.info.state === TransferStateCode.Paused;
    /** @type {(() => void) | undefined} */
    let cancelConflict;
    const done = trackAbort(manager, sessionId, key, explicit, async () => {
      if (previous) {
        // Upgrade a deadline-only abort if it skipped a conflicting owner.
        const cleared = await previous;
        if (typeof cleared === 'string') return cleared;
      }
      const snapshot = await restore;
      // Closing releases the old snapshot. Resolve the live store afresh so
      // reopening this background session cannot inherit a stalled lookup.
      const bg = snapshot?.bg ?? (opening?.controller.signal.aborted
        ? await manager.resolveBackgroundFetch() : await store);
      if (!bg) return;
      const original = snapshot?.plans.get(transferId);
      if (paused && snapshot && !original) return;
      let target = explicit ? original?.id ?? id : id;
      let reg = request && await request.catch(() => undefined);
      if (!reg) {
        reg = await bg.get(target);
        if (!reg) {
          const owner = explicit ? (await backgroundPlans(bg, backgroundId)).get(transferId) : original;
          if (owner && (explicit || owner.id !== target)) {
            target = owner.id;
            reg = await bg.get(target);
          }
        }
      }
      // A completed POST has already left the store. Only an explicit
      // cancellation authorizes replacing its exact opening snapshot.
      if (!reg) return explicit ? target : undefined;
      if (reg.id !== id) {
        if (backgroundId === null || decodeFetchId(backgroundId, reg.id)?.transferId !== transferId) return;
        if (!explicit) {
          // Keep the skipped handle, never a lookup that could abort a later reuse of the ID.
          const conflict = reg;
          cancelConflict = () => trackAbort(manager, sessionId, key, true, () => abortRegistration(bg, conflict));
          return;
        }
      }
      return abortRegistration(bg, reg);
    });
    if (!explicit) {
      // An explicit cancel can arrive during cleanup or after it skipped a conflict.
      entry.cancelPending = () => cancel(true, done);
      void done.then(() => { if (entry.cancelPending) entry.cancelPending = cancelConflict; });
    }
  };
  entry.abortBackground = () => {
    if (!lookup && priorAbort?.explicit) return;
    cancel(entry.cancelled, lookup ? undefined : priorAbort?.done);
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
   * @param {HoldResponse} hold
   * @param {boolean} [refused]
   */
  const claim = async (bg, hold, refused = false) => {
    // The opening snapshot may predate another tab's start. Look again while holding the lock.
    // After a refusal get(id) is authoritative, even if getIds() still includes an aborted ID.
    /** @type {{ id: string, plan: BackgroundPlan } | undefined} */
    let previous;
    // A just-retired handle may still be visible. Never hide a new live owner,
    // even if the browser reused the very same registration ID.
    /** @param {string} target */
    const current = async (target) => {
      const reg = await bg.get(target);
      return target === replaced && reg?.result !== '' ? undefined : reg;
    };
    // Keep a single promise through both reads. Ownership can change during getIds().
    lookup = (async () => {
      const exact = await current(id);
      if (exact) return exact;
      previous = (await backgroundPlans(bg, backgroundId)).get(transferId);
      if (!previous) return;
      if (previous.id === id) return current(id);
      const conflict = previous;
      return withResponse(conflict.id, async (holdConflict) => {
        const reg = await current(conflict.id);
        if (reg && queued() && !entry.pausing) {
          // The rejected request's deadline must never abort the original.
          clearDeadline(entry);
          manager.onState({
            transferId, state: TransferStateCode.Failed, statusCode: null, metrics: null,
            errorMessage: `transfer '${transferId}' already exists with a different request`,
          });
          if (queued()) attachBackgroundFetch(manager, sessionId, conflict.plan, bg, reg, holdConflict);
        }
        return reg;
      }, signal);
    })();
    const existing = await lookup;
    if (existing && previous && previous.id !== id) return true;
    if (!queued() || entry.pausing) return false;
    if (!existing) {
      // A registration already present when we opened the session may have just finished its POST.
      const snapshot = previous ?? (await restore)?.plans.get(transferId);
      if (!refused && snapshot && snapshot.id !== replaced) {
        throw new Error('background transfer ended during restore');
      }
      return false;
    }
    attachBackgroundFetch(manager, sessionId, plan, bg, existing, hold);
    return true;
  };

  /** @param {BackgroundFetchManagerLike} bg @param {HoldResponse} hold */
  const start = async (bg, hold) => {
    if (await Promise.race([claim(bg, hold), interrupted])) return true;
    if (!queued() || !options || (plan.timeoutMs ?? 0) > 0 || entry.pausing) return false;
    // Chrome follows background redirects despite redirect: 'error' and sends every header.
    if (manager.schemePolicy(sessionId) !== 'HttpAndHttps' || session?.redirectPolicy != null) return false;
    const headers = init.headers instanceof Headers ? init.headers : new Headers(init.headers);
    if (NvHttpPolicy.originBoundHeaders.some((name) => headers.has(name))) return false;
    const request = new Request(plan.url, { ...init, headers, redirect: 'error' });
    let reg;
    submitting = true;
    hold(entry);
    try {
      const submitted = bg.fetch(id, [request], { title: options.notificationTitle || transferId });
      lookup = submitted;
      reg = await submitted;
    } catch {
      // Chrome uses TypeError for both permission denial and a duplicate. Only a successful
      // lookup that finds no owner authorizes a fallback, whatever the exception was.
      submitting = false;
      if (signal?.aborted) return false;
      return Promise.race([claim(bg, hold, true), interrupted]);
    }
    if (queued()) attachBackgroundFetch(manager, sessionId, plan, bg, reg, hold);
    return true;
  };

  const run = async () => {
    const bg = await store;
    if (priorAbort) {
      const aborted = await priorAbort.done;
      if (aborted === false) throw new Error('could not cancel the previous background transfer');
      replaced = aborted;
    }
    if (!bg || !queued() || entry.pausing) return false;
    return withWebLock(key, { signal }, () => withResponse(id, (hold) => start(bg, hold), signal));
  };
  try {
    return await Promise.race([run(), interrupted]);
  } finally {
    // A timed download can pause before worker discovery. Its token remains
    // valid, but an explicit cancel must still reach a late browser owner.
    if (!entry.bgReg && !(entry.pausing && entry.restoring)) entry.abortBackground = undefined;
    entry.restoring = false;
    signal?.removeEventListener('abort', interrupt);
  }
}
