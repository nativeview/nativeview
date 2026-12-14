// @ts-check
/**
 * Browser API probes and notification option mapping for the notifications host: the
 * `Notification` constructor, Service Worker container and Badging API lookups, quiet closing,
 * and the `NotificationOptions` both delivery paths share.
 */

/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationRequest} NotificationRequest */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationAction} NotificationAction */
/**
 * `NotificationOptions` plus the persistent-notification fields the DOM lib omits.
 * @typedef {{ action: string, title: string, type?: 'text', placeholder?: string }} WorkerAction
 * @typedef {NotificationOptions & { actions?: WorkerAction[], image?: string, renotify?: boolean }} ShowOptions
 */

/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationPermission} NotificationPermission */

export const PERM_NOT_DETERMINED = /** @type {NotificationPermission} */ (0);
export const PERM_DENIED = /** @type {NotificationPermission} */ (1);
export const PERM_GRANTED = /** @type {NotificationPermission} */ (2);

const URGENCY_CRITICAL = 2;
const ATTACHMENT_IMAGE = 0;
const ACTION_TEXT_INPUT = 1;

/**
 * Maps Web `Notification.permission` string to `NotificationPermission`.
 * @param {string | undefined} raw
 * @returns {NotificationPermission}
 */
export function mapPermission(raw) {
  if (raw === 'granted') return PERM_GRANTED;
  if (raw === 'denied') return PERM_DENIED;
  return PERM_NOT_DETERMINED;
}

/**
 * `Notification.requestPermission()` in both forms: Safari only supports the legacy callback,
 * others return a Promise; whichever answers first wins.
 * @param {typeof Notification} Ctor
 * @returns {Promise<string>}
 */
export function requestPermissionCompat(Ctor) {
  return new Promise((resolve, reject) => {
    let settled = false;
    /** @param {(v: any) => void} fn */
    const once = (fn) => (/** @type {any} */ v) => {
      if (!settled) {
        settled = true;
        fn(v);
      }
    };
    try {
      const maybePromise = Ctor.requestPermission(/** @type {NotificationPermissionCallback} */ (once(resolve)));
      if (maybePromise && typeof maybePromise.then === 'function') maybePromise.then(once(resolve), once(reject));
    } catch (err) {
      once(reject)(err);
    }
  });
}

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
 * The first `https:` image attachment (the only attachment scheme a page can load; `file://` and
 * `asset://` are native-only), resolved for the notification.
 * @param {NotificationRequest} request
 * @returns {string | null}
 */
function imageOf(request) {
  const att = request.attachments.find((a) => a.kind === ATTACHMENT_IMAGE && /^https:\/\//i.test(a.uri));
  if (!att) return null;
  try {
    return new URL(att.uri).href;
  } catch {
    return null;
  }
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
 * Formats optional compact label and progress bar for a live notification.
 * @param {NotificationRequest} request
 * @returns {string}
 */
function formatBody(request) {
  const { subtitle, body, live } = request;
  const base = subtitle ? (body ? `${subtitle}\n${body}` : subtitle) : body;
  if (!live) return base;
  const parts = [];
  if (live.compactLabel) parts.push(live.compactLabel);
  if (live.progress !== null) {
    if (live.progress.value !== null) {
      const clamped = Math.max(0, Math.min(1, live.progress.value));
      const pct = Math.round(clamped * 100);
      const filled = Math.round(clamped * 10);
      parts.push(`${'█'.repeat(filled)}${'░'.repeat(10 - filled)} ${pct}%`);
    } else {
      parts.push('…');
    }
  }
  const liveLine = parts.join(' · ');
  if (!liveLine) return base;
  return base ? `${base}\n${liveLine}` : liveLine;
}

/**
 * Options shared by worker and in-page delivery (`data` carries what the worker relays back).
 * @param {NotificationRequest} request
 * @param {boolean} silent
 * @param {boolean} [isLiveUpdate]
 * @returns {ShowOptions}
 */
export function showOptions(request, silent, isLiveUpdate = false) {
  /** @type {ShowOptions} */
  const options = {
    body: formatBody(request),
    // Always bind the browser `tag` to the deterministic `request.id` so distinct ids sharing a
    // logical `request.tag` do not replace each other in the tray.
    tag: request.id,
    silent: silent || isLiveUpdate,
    requireInteraction: request.urgency === URGENCY_CRITICAL,
    data: {
      nvId: request.id,
      nvUrl: request.url,
      nvData: request.data,
      nvActions: request.actions.map((a) => a.id),
      nvBackground: request.actions.filter((a) => !a.foreground).map((a) => a.id),
      // The worker tells replies from clicks by this list, not by the browser echoing `type: 'text'`.
      nvTextActions: request.actions.filter((a) => a.kind === ACTION_TEXT_INPUT).map((a) => a.id),
    },
  };
  if (isLiveUpdate) options.renotify = false;
  const image = imageOf(request);
  if (image) options.image = image;
  return options;
}

/**
 * The Service Worker action for `a`: a text-input action becomes an inline reply field
 * (`type: 'text'`, answered through `NotificationEvent.reply`) where the browser supports it
 * (Chromium on Android, Windows, and Linux); other browsers render it as a button.
 * @param {NotificationAction} a
 * @returns {WorkerAction}
 */
export function workerAction(a) {
  if (a.kind !== ACTION_TEXT_INPUT) return { action: a.id, title: a.label };
  return a.inputPlaceholder === null
    ? { action: a.id, title: a.label, type: 'text' }
    : { action: a.id, title: a.label, type: 'text', placeholder: a.inputPlaceholder };
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
