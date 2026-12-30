// @ts-check
import { attachBackgroundFetch } from './background.js';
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

/** @param {BackgroundFetchRegistrationLike} registration */
export async function abortRegistration(registration) {
  try { await registration.abort(); } catch { /* The browser may have already finished. */ }
}

/** Access to the Web Locks API can itself be restricted by storage settings. */
function webLocks() {
  try { return globalThis.navigator?.locks; } catch { return undefined; }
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
  const current = () => manager.transfers.get(transferId) === entry;
  const queued = () => current() && manager.sessions.get(sessionId) === session &&
    !entry.cancelled && entry.info.state === TransferStateCode.Queued;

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
    let existing = await bg.get(id);
    const previous = existing ? undefined : (await backgroundPlans(bg, backgroundId)).get(transferId);
    // A competing owner can become visible between the two reads on browsers without locks.
    if (previous) existing = await bg.get(previous.id);
    if (!queued() || entry.pausing) {
      if (existing && entry.cancelled && current()) void abortRegistration(existing);
      return false;
    }
    if (!existing) {
      // A registration already present when we opened the session may have just finished its POST.
      if (!refused && (previous || (await restore)?.plans.has(transferId))) {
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
    else if (entry.cancelled && current()) void abortRegistration(existing);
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
    try {
      reg = await bg.fetch(id, [request], { title: options.notificationTitle || transferId });
    } catch {
      // Chrome uses TypeError for both permission denial and a duplicate. Only a successful
      // lookup that finds no owner authorizes a fallback, whatever the exception was.
      submitting = false;
      if (signal?.aborted) interrupt();
      return Promise.race([claim(bg, true), interrupted]);
    }
    if (queued()) attachBackgroundFetch(manager, sessionId, plan, reg);
    else void abortRegistration(reg);
    return true;
  };

  const run = async () => {
    const restored = await restore;
    const bg = restore ? restored?.bg : await manager.resolveBackgroundFetch();
    if (!bg) return false;
    if (!queued() || entry.pausing) {
      // An immediate cancellation during session restoration still owns the original POST.
      const prior = restored?.plans.get(transferId);
      if (prior && entry.cancelled && current()) {
        const original = await bg.get(prior.id);
        if (original && current()) void abortRegistration(original);
      }
      return false;
    }
    const locks = webLocks();
    const key = 'nv-http:' + JSON.stringify([backgroundId, transferId]);
    return locks?.request ? locks.request(key, { signal }, () => start(bg)) : start(bg);
  };
  try {
    return await Promise.race([run(), interrupted]);
  } finally {
    signal?.removeEventListener('abort', interrupt);
  }
}
