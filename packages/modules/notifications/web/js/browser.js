// @ts-check
/**
 * Browser API probes and notification option mapping for the notifications host: the
 * `Notification` constructor, Service Worker container and Badging API lookups, quiet closing,
 * and the `NotificationOptions` both delivery paths share.
 */

/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationRequest} NotificationRequest */
/**
 * `NotificationOptions` plus the persistent-notification fields the DOM lib omits.
 * @typedef {NotificationOptions & { actions?: { action: string, title: string }[], image?: string }} ShowOptions
 */

const URGENCY_CRITICAL = 2;
const ATTACHMENT_IMAGE = 0;
/** Schemes a browser notification can load an image from. */
const IMAGE_SCHEMES = new Set(['https:', 'http:', 'data:', 'blob:']);

/** @returns {typeof Notification | null} */
export function getNotificationCtor() {
  const ctor = /** @type {{ Notification?: typeof Notification }} */ (globalThis).Notification;
  return typeof ctor === 'function' ? ctor : null;
}

/** @returns {ServiceWorkerContainer | undefined} */
export function serviceWorkerContainer() {
  return globalThis.navigator?.serviceWorker ?? undefined;
}

/** @returns {{ setAppBadge(n: number): Promise<void>, clearAppBadge(): Promise<void> } | null} */
export function badgeApi() {
  const nav = /** @type {{ setAppBadge?: unknown, clearAppBadge?: unknown } | undefined} */ (globalThis.navigator);
  return nav && typeof nav.setAppBadge === 'function' && typeof nav.clearAppBadge === 'function'
    ? /** @type {any} */ (nav)
    : null;
}

export function isPageVisible() {
  return globalThis.document?.visibilityState === 'visible';
}

/**
 * The first image attachment a browser can load, resolved against the page.
 * @param {NotificationRequest} request
 * @returns {string | null}
 */
function imageOf(request) {
  for (const a of request.attachments) {
    if (a.kind !== ATTACHMENT_IMAGE) continue;
    try {
      const url = new URL(a.uri, globalThis.location?.href);
      if (IMAGE_SCHEMES.has(url.protocol)) return url.href;
    } catch {
      // Unresolvable URIs (`file://` / `asset://` outside a page) are skipped.
    }
  }
  return null;
}

/**
 * Detaches all DOM event handlers before closing a browser `Notification` so programmatic
 * replacement, cancellation, or disposal never fires a spurious `dismissed` event.
 * @param {Notification} notif
 */
export function closeQuietly(notif) {
  notif.onclick = null;
  notif.onclose = null;
  notif.onerror = null;
  try {
    notif.close();
  } catch {
    // Ignore close errors on already-dismissed browser notifications.
  }
}

/**
 * Closes every worker notification matching `tag` (all when `undefined`); programmatic `close()`
 * fires no `notificationclose`, so no spurious `dismissed` follows.
 * @param {ServiceWorkerRegistration | null} reg
 * @param {string} [tag]
 */
export function closeWorkerNotifications(reg, tag) {
  reg?.getNotifications(tag === undefined ? undefined : { tag }).then(
    (list) => list.forEach((n) => n.close()),
    () => {},
  );
}

/**
 * Options shared by worker and in-page delivery (`data` carries what the worker relays back).
 * @param {NotificationRequest} request
 * @param {boolean} silent
 * @returns {ShowOptions}
 */
export function showOptions(request, silent) {
  const { subtitle, body } = request;
  /** @type {ShowOptions} */
  const options = {
    body: subtitle ? (body ? `${subtitle}\n${body}` : subtitle) : body,
    // Always bind the browser `tag` to the deterministic `request.id` so distinct ids sharing a
    // logical `request.tag` do not replace each other in the tray.
    tag: request.id,
    silent,
    requireInteraction: request.urgency === URGENCY_CRITICAL,
    data: {
      nvId: request.id,
      nvUrl: request.url,
      nvData: request.data,
      nvActions: request.actions.map((a) => a.id),
      nvBackground: request.actions.filter((a) => !a.foreground).map((a) => a.id),
    },
  };
  const image = imageOf(request);
  if (image) options.image = image;
  return options;
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
