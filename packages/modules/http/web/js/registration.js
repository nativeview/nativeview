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
 * @param {Promise<{bg: BackgroundFetchManagerLike, plans: Awaited<ReturnType<typeof backgroundPlans>>} | null>} [restore]
 */
export async function registerTransfer(manager, entry, plan, init, options, restore) {
  const { sessionId, transferId } = entry.info;
  const session = manager.sessions.get(sessionId);
  const backgroundId = session?.backgroundId ?? null;
  const id = encodeFetchId(backgroundId, plan);
  const key = registrationKey(backgroundId, transferId);
  const priorAbort = manager._pendingAborts.get(key);
  const store = restore ? restore.then((snapshot) => snapshot?.bg) : manager.resolveBackgroundFetch();
  /** @type {Promise<BackgroundFetchRegistrationLike | null | undefined> | undefined} */
  let lookup;
  /** @type {string | undefined} */
  let replaced;
  const queued = () => manager.transfers.get(transferId) === entry && manager.sessions.get(sessionId) === session &&
    !entry.cancelled && entry.info.state === TransferStateCode.Queued;

  // The caller cancels an ID, whereas a deadline belongs only to its own request.
  entry.abortBackground = () => {
    const request = lookup;
    if (!request && priorAbort) return;
    const explicit = entry.cancelled;
    trackAbort(manager, sessionId, key, async () => {
      const snapshot = restore ? await restore : null;
      const bg = restore ? snapshot?.bg : await store;
      if (!bg) return;
      let reg = request && await request.catch(() => undefined);
      if (!reg) {
        const previous = explicit && snapshot?.plans.get(transferId);
        reg = await bg.get(previous ? previous.id : id);
        if (!reg && explicit) {
          const owner = (await backgroundPlans(bg, backgroundId)).get(transferId);
          if (owner) reg = await bg.get(owner.id);
        }
      }
      if (!reg) return;
      if (reg.id !== id && !(explicit && backgroundId !== null &&
          decodeFetchId(backgroundId, reg.id)?.transferId === transferId)) return;
      return abortRegistration(bg, reg);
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
      const aborted = await priorAbort;
      if (aborted === false) throw new Error('could not cancel the previous background transfer');
      replaced = aborted;
    }
    if (!bg || !queued() || entry.pausing) return false;
    return withWebLock(key, { signal }, () => withResponse(id, (hold) => start(bg, hold), signal));
  };
  try {
    return await Promise.race([run(), interrupted]);
  } finally {
    if (!entry.bgReg) entry.abortBackground = undefined;
    signal?.removeEventListener('abort', interrupt);
  }
}
