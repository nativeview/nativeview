// @ts-check
/**
 * W3C Web Push for the browser notifications host: VAPID key decoding, Service Worker
 * registration (waiting for an active worker), `PushManager.subscribe` / `unsubscribe`, and the
 * `PushSubscription` -> `PushRegistration` mapping (`endpoint` -> `token`, base64url `p256dh` /
 * `auth` keys).
 */

/** @typedef {import('../ts/notifications_hybrid.generated.js')} Gen */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushRegistration} PushRegistration */

/** @type {Gen['PushTransportKind']} */
export const PushTransport = { None: 0, Apns: 1, Fcm: 2, WebPush: 3, Wns: 4, UnifiedPush: 5, Custom: 6 };

/** Script URL registered when `PushRegisterConfig.serviceWorkerPath` is absent and no worker exists. */
export const DEFAULT_SERVICE_WORKER_PATH = '/nv-notifications-sw.js';

/** Subdirectory worker scripts need a matching Service-Worker-Allowed response header. */
export const DEFAULT_SERVICE_WORKER_SCOPE = '/';

/** Uncompressed P-256 public key length (`0x04 || X || Y`), the only VAPID key form browsers take. */
const VAPID_KEY_BYTES = 65;
const BASE64URL = /^[A-Za-z0-9_-]+={0,2}$/;

/**
 * Decodes base64url (padding optional, but when present it must complete the last quantum);
 * `null` for malformed input.
 * @param {string} text
 * @returns {Uint8Array<ArrayBuffer> | null}
 */
export function base64UrlToBytes(text) {
  if (!BASE64URL.test(text)) return null;
  const bare = text.replace(/=+$/, '');
  if (bare.length !== text.length && (text.length % 4 !== 0 || bare.length % 4 === 0)) return null;
  const b64 = bare.replace(/-/g, '+').replace(/_/g, '/');
  if (b64.length % 4 === 1) return null;
  try {
    const raw = atob(b64 + '='.repeat((4 - (b64.length % 4)) % 4));
    const out = new Uint8Array(raw.length);
    for (let i = 0; i < raw.length; i += 1) out[i] = raw.charCodeAt(i);
    return out;
  } catch {
    return null;
  }
}

/**
 * Encodes bytes as unpadded base64url; `null` for a missing key.
 * @param {ArrayBuffer | null | undefined} buf
 * @returns {string | null}
 */
export function bytesToBase64Url(buf) {
  if (!buf) return null;
  const bytes = new Uint8Array(buf);
  let raw = '';
  for (let i = 0; i < bytes.length; i += 1) raw += String.fromCharCode(/** @type {number} */ (bytes[i]));
  return btoa(raw).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

/**
 * Decodes a VAPID application server key: 65 bytes starting with `0x04`, else `null` (whitespace
 * is never trimmed: the contract rejects it).
 * @param {string} key
 * @returns {Uint8Array<ArrayBuffer> | null}
 */
export function decodeVapidKey(key) {
  const bytes = base64UrlToBytes(key);
  return bytes && bytes.length === VAPID_KEY_BYTES && bytes[0] === 0x04 ? bytes : null;
}

/**
 * Maps a subscription's wire fields to a `PushRegistration`.
 * @param {{ endpoint: string, p256dh: string | null, auth: string | null }} sub
 * @returns {PushRegistration}
 */
export function pushRegistrationOf(sub) {
  return {
    transport: PushTransport.WebPush,
    token: sub.endpoint,
    webPushP256dh: sub.p256dh,
    webPushAuth: sub.auth,
    sandbox: false,
  };
}

/**
 * The wire fields of a live `PushSubscription`.
 * @param {PushSubscription} sub
 */
export function subscriptionWire(sub) {
  return {
    endpoint: sub.endpoint,
    p256dh: bytesToBase64Url(sub.getKey('p256dh')),
    auth: bytesToBase64Url(sub.getKey('auth')),
  };
}

/** @param {ServiceWorkerRegistration | null} reg */
const activeWorker = (reg) => reg?.active && reg.active.state !== 'redundant' ? reg.active : null;

/**
 * Resolves once `reg` has an active worker (a fresh registration is still installing).
 * @param {ServiceWorkerRegistration} reg
 * @returns {Promise<ServiceWorkerRegistration>}
 */
export function whenActive(reg) {
  if (activeWorker(reg)) return Promise.resolve(reg);
  const worker = reg.installing ?? reg.waiting;
  if (!worker) return Promise.reject(new DOMException('Service Worker has no installing worker', 'InvalidStateError'));
  return new Promise((resolve, reject) => {
    const onState = () => {
      if (worker.state === 'activated') {
        worker.removeEventListener('statechange', onState);
        resolve(reg);
      } else if (worker.state === 'redundant') {
        worker.removeEventListener('statechange', onState);
        reject(new DOMException('Service Worker became redundant before activating', 'InvalidStateError'));
      }
    };
    worker.addEventListener('statechange', onState);
    // The worker may have activated (or died) before the listener existed.
    onState();
  });
}

/**
 * The registration push binds to: `path` when given, else the page's existing registration, else
 * `DEFAULT_SERVICE_WORKER_PATH`; always with an active worker.
 * @param {ServiceWorkerContainer} container
 * @param {string | null} path
 * @param {string} [scope] Explicit during page startup. Push reuses that scope for the same script.
 * @returns {Promise<ServiceWorkerRegistration>}
 */
export async function ensureRegistration(container, path, scope) {
  if (scope === undefined && current?.container === container && (!path || current.url === resolveWorkerUrl(path))) {
    const cached = current;
    const active = await cached.task;
    if (active && activeWorker(active)) return active;
    if (active) {
      // A stale registration must be renewed at the original scope, even on a pathless subscription.
      scope = cached.scope;
      path ??= cached.url;
      if (current === cached) current = null;
    }
  }
  scope ??= DEFAULT_SERVICE_WORKER_SCOPE;
  const existing = await container.getRegistration?.(path ? scope : undefined);
  if (existing) {
    const worker = activeWorker(existing) ?? existing.installing ?? existing.waiting;
    const base = globalThis.location?.href ?? existing.scope;
    if (worker && worker.state !== 'redundant' &&
        (!path || (worker.scriptURL === resolveWorkerUrl(path, base) && existing.scope === resolveWorkerUrl(scope, base)))) {
      return whenActive(existing);
    }
  }
  return whenActive(await container.register(path ?? DEFAULT_SERVICE_WORKER_PATH, { scope }));
}

/**
 * Byte-equality of two key buffers.
 * @param {ArrayBuffer | null | undefined} a
 * @param {Uint8Array} b
 */
function sameKey(a, b) {
  if (!a || a.byteLength !== b.length) return false;
  const av = new Uint8Array(a);
  return av.every((v, i) => v === b[i]);
}

/**
 * Subscribes `reg` with `applicationServerKey`, reusing a matching subscription and replacing one
 * bound to a different key (`subscribe` rejects a key change with `InvalidStateError`).
 * @param {ServiceWorkerRegistration} reg
 * @param {Uint8Array<ArrayBuffer>} applicationServerKey
 * @returns {Promise<PushSubscription>}
 */
export async function subscribe(reg, applicationServerKey) {
  const current = await reg.pushManager.getSubscription();
  if (current) {
    if (sameKey(current.options.applicationServerKey, applicationServerKey)) return current;
    await current.unsubscribe();
  }
  return reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey });
}

/** @type {{ container: ServiceWorkerContainer, url: string, scope: string, registration?: ServiceWorkerRegistration, task: Promise<ServiceWorkerRegistration | null> } | null} */
let current = null;

/**
 * Resolves `path` against `location.href` when available so repeated registrations compare the
 * same canonical URL as `ServiceWorker.scriptURL`.
 * @param {string} path
 */
function resolveWorkerUrl(path, base = globalThis.location?.href) {
  try {
    return base ? new URL(path, base).href : path;
  } catch {
    return path;
  }
}

/**
 * Registers the notifications Service Worker at `path` (reusing a matching existing registration
 * or an identical in-flight registration) and invokes `onActive` once the worker activates.
 * @param {ServiceWorkerContainer | null | undefined} container
 * @param {string} [path]
 * @param {string} [scope]
 * @param {(reg: ServiceWorkerRegistration) => void} [onActive]
 * @returns {Promise<ServiceWorkerRegistration | null>}
 */
export function registerWorkerOnce(container, path = DEFAULT_SERVICE_WORKER_PATH, scope = DEFAULT_SERVICE_WORKER_SCOPE, onActive = () => {}) {
  if (!container || typeof container.register !== 'function') return Promise.resolve(null);
  const url = resolveWorkerUrl(path);
  const scopeUrl = resolveWorkerUrl(scope);
  if (current?.container === container && current.url === url && current.scope === scopeUrl) {
    const pending = pendingWorkerFor(container);
    if (pending) return pending;
  }

  const task = ensureRegistration(container, path, scope).then((active) => {
    if (current?.task === task) {
      current.registration = active;
      onActive(active);
    }
    return active;
  }).catch(() => {
    if (current?.task === task) current = null;
    return null;
  });
  current = { container, url, scope: scopeUrl, task };
  return task;
}

/**
 * Returns the active/in-flight registration promise started by `registerWorkerOnce` for
 * `container`, or `null` if none belongs to this container.
 * @param {ServiceWorkerContainer | null | undefined} container
 * @returns {Promise<ServiceWorkerRegistration | null> | null}
 */
export function pendingWorkerFor(container) {
  if (!current || current.container !== container) return null;
  if (current.registration && !activeWorker(current.registration)) return null;
  return current.task;
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
