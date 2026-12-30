// @ts-check
import { decodeFetchId } from './plan.js';

const RESPONSE_GRACE_MS = 5_000;

/** @param {string} id */
function channel(id) {
  try {
    return new BroadcastChannel('nv-http-bgfetch:' + id);
  } catch {
    // Storage restrictions can disable messaging even when the API exists.
    return null;
  }
}

/** Release the worker's hold without sending any response bytes. @param {string} id */
export function acknowledgeResponse(id) {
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
 * Install this handler once when your service worker starts. Chrome may discard the
 * records as soon as the success event ends, before the page even receives progress.
 * @param {EventTarget} [scope] The service worker global scope.
 */
export function installBackgroundFetch(scope = globalThis) {
  scope.addEventListener('backgroundfetchsuccess', (event) => {
    const success = /** @type {Event & {registration: {id: string}, waitUntil(promise: Promise<void>): void}} */ (event);
    const { id } = success.registration;
    if (!decodeFetchId(undefined, id)) return;
    success.waitUntil(new Promise((resolve) => {
      const port = channel(id);
      const release = () => {
        clearTimeout(timer);
        port?.close();
        resolve();
      };
      // A closed page, a page that finished first, or no messaging support must never strand the event.
      const timer = setTimeout(release, RESPONSE_GRACE_MS);
      if (port) port.onmessage = ({ data }) => { if (data === 'read') release(); };
    }));
  });
}
