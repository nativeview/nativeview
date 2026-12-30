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

/** Best effort for browsers without Web Locks. @param {string} id */
function acknowledgeResponse(id) {
  const port = channel(id);
  if (!port) return;
  try {
    port.postMessage('read');
  } catch {
    // Losing the channel only delays release until the worker's grace period elapses.
  } finally {
    port.close();
  }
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
    const fallback = () => hold().then(() => acknowledgeResponse(id));
    void withWebLock(readLockName(id), { mode: 'shared', signal }, hold, fallback).catch(reject);
  });
}

/** @param {string} id @param {AbortSignal} signal @returns {Promise<void>} */
function waitForMessage(id, signal) {
  return new Promise((resolve) => {
    const port = channel(id);
    const finish = () => {
      signal.removeEventListener('abort', finish);
      port?.close();
      resolve();
    };
    if (signal.aborted) return finish();
    signal.addEventListener('abort', finish, { once: true });
    if (port) port.onmessage = ({ data }) => { if (data === 'read') finish(); };
  });
}

/** @param {string} id */
async function waitForReaders(id) {
  const controller = new AbortController();
  const { signal } = controller;
  const timer = setTimeout(() => controller.abort(), RESPONSE_GRACE_MS);
  try {
    // A cold worker has no messages to replay. It acquires immediately if every reader has left.
    await withWebLock(readLockName(id), { mode: 'exclusive', signal }, async () => {},
      () => waitForMessage(id, signal));
  } catch {
    if (!signal.aborted) await waitForMessage(id, signal);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Install this handler once when your service worker starts. Chrome may discard the
 * records as soon as the success event ends, before the page even receives progress.
 * @param {EventTarget} [scope] The service worker global scope.
 */
export function installBackgroundFetch(scope = globalThis) {
  scope.addEventListener('backgroundfetchsuccess', (event) => {
    const success = /** @type {Event & {registration: {id: string}, waitUntil(promise: Promise<void>): void}} */ (event);
    const { id } = success.registration;
    if (!decodeFetchId(undefined, id)) return;
    success.waitUntil(waitForReaders(id));
  });
}
