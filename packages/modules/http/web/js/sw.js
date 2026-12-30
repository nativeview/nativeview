// @ts-check
import { decodeFetchId } from './plan.js';
import { withWebLock } from './locks.js';

const RESPONSE_GRACE_MS = 5_000;

/** Separate from the brief creation lock, which covers all plans for one caller ID. @param {string} id */
const readLockName = (id) => 'nv-http-bgfetch:' + id;

/** @param {string} id */
function channel(id) {
  try {
    return new BroadcastChannel(readLockName(id));
  } catch {
    // Storage restrictions can disable messaging even when the API exists.
    return null;
  }
}

/**
 * Messages only supplement the lock. A page may miss either the worker's
 * initial announcement or its own inquiry while the other side starts.
 * @param {BroadcastChannel | null} port
 * @param {string | {failureReason: string}} message
 */
function send(port, message) {
  try { port?.postMessage(message); } catch { /* Storage restrictions can change during a fetch. */ }
}

/**
 * Ask only while retirement is possible. A new fetch can reuse the same browser ID.
 * @param {string} id
 * @param {(reason: string) => void} receive
 */
export function observeOutcome(id, receive) {
  const port = channel(id);
  if (port) {
    port.onmessage = ({ data }) => {
      if (typeof data?.failureReason === 'string') receive(data.failureReason);
    };
    send(port, 'outcome');
  }
  return () => port?.close();
}

/**
 * The lock callback runs only after the grant. Keep it alive until the reader
 * releases the record, independently of the shorter creation lock.
 * @param {string} id
 * @param {AbortSignal} [signal]
 * @returns {Promise<{release: () => void, released: Promise<void>}>}
 */
export function retainResponse(id, signal) {
  return new Promise((resolve, reject) => {
    const hold = () => {
      /** @type {() => void} */
      let release = () => {};
      /** @type {Promise<void>} */
      const released = new Promise((done) => { release = done; });
      resolve({ release, released });
      return released;
    };
    const fallback = () => hold().then(() => {
      const port = channel(id);
      send(port, 'read');
      port?.close();
    });
    void withWebLock(readLockName(id), { mode: 'shared', signal }, hold, fallback).catch(reject);
  });
}

/**
 * Publish while holding the records, so a busy reader can ask again after
 * processing its stale handle. Without locks, use a best-effort read receipt.
 * @param {string} id
 * @param {string} failureReason
 */
async function waitForReaders(id, failureReason) {
  const controller = new AbortController();
  const { signal } = controller;
  const timer = setTimeout(() => controller.abort(), RESPONSE_GRACE_MS);
  const port = channel(id);
  /** @type {Promise<void>} */
  const receipt = new Promise((resolve) => {
    signal.addEventListener('abort', () => resolve(), { once: true });
    if (!port) return;
    port.onmessage = ({ data }) => {
      if (data === 'read') resolve();
      if (data === 'outcome') send(port, { failureReason });
    };
    send(port, { failureReason });
  });
  try {
    await withWebLock(readLockName(id), { mode: 'exclusive', signal }, async () => {}, () => receipt);
  } catch {
    if (!signal.aborted) await receipt;
  } finally {
    clearTimeout(timer);
    controller.abort();
    port?.close();
  }
}

/**
 * Install this handler once when your service worker starts. Chrome may discard the
 * records as soon as the event ends, before the page even receives progress.
 * @param {EventTarget} [scope] The service worker global scope.
 */
export function installBackgroundFetch(scope = globalThis) {
  for (const type of ['backgroundfetchsuccess', 'backgroundfetchfail', 'backgroundfetchabort']) {
    scope.addEventListener(type, (event) => {
      const terminal = /** @type {Event & {registration: {id: string, failureReason?: string},
        waitUntil(promise: Promise<void>): void}} */ (event);
      const { id, failureReason } = terminal.registration;
      if (!decodeFetchId(undefined, id)) return;
      const reason = type === 'backgroundfetchabort' ? 'aborted'
        : type === 'backgroundfetchfail' ? failureReason || 'background fetch failed' : '';
      terminal.waitUntil(waitForReaders(id, reason));
    });
  }
}
