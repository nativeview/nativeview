// @ts-check
/**
 * Browser implementation of the `Notifications` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_notifications::export_notifications_web_host!` and type-checked against the
 * generated `HybridNotificationsHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 *
 * Validation and control-character sanitization run once in Rust (`NotificationsRules`) before
 * requests reach this host; this file handles the browser Notification API and bounded event queue.
 */

import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';

/** @typedef {import('../ts/notifications_hybrid.generated.js').HybridNotificationsHost} HybridNotificationsHost */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventRecord} NotificationEventRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationPermission} NotificationPermission */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationRequest} NotificationRequest */
/** @typedef {import('../ts/notifications_hybrid.generated.js').HybridNotificationsEvents} HybridNotificationsEvents */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

const PERM_NOT_DETERMINED = /** @type {NotificationPermission} */ (0);
const PERM_DENIED = /** @type {NotificationPermission} */ (1);
const PERM_GRANTED = /** @type {NotificationPermission} */ (2);

const EVENT_CLICKED = 1;
const EVENT_DISMISSED = 2;

/**
 * Maps Web `Notification.permission` string to `NotificationPermission`.
 * @param {string | undefined} raw
 * @returns {NotificationPermission}
 */
function mapPermission(raw) {
  if (raw === 'granted') return PERM_GRANTED;
  if (raw === 'denied') return PERM_DENIED;
  return PERM_NOT_DETERMINED;
}

/** @returns {typeof Notification | null} */
function getNotificationCtor() {
  if (typeof globalThis === 'undefined') return null;
  const ctor = /** @type {{ Notification?: typeof Notification }} */ (globalThis).Notification;
  return typeof ctor === 'function' ? ctor : null;
}

/** @implements {HybridNotificationsHost} */
class WebNotificationsHost {
  /**
   * @param {HybridNotificationsEvents | undefined} events
   * @param {HybridHostRuntime} rt
   */
  constructor(events, rt) {
    this.events = events;
    this.rt = rt;
    /** @type {Map<string, Notification>} */
    this.active = new Map();
    /** @type {NotificationEventRecord[]} */
    this.queue = [];
    this.maxPending = NvNotificationsPolicy.maxNotificationPendingEvents;
  }

  /**
   * @param {1 | 2} kind
   * @param {string} id
   * @param {number | null} actionIndex
   */
  recordEvent(kind, id, actionIndex) {
    if (this.queue.length >= this.maxPending) {
      this.queue.shift();
    }
    this.queue.push({ kind, id, actionIndex });
    if (this.events) {
      if (kind === EVENT_CLICKED) {
        this.events.clicked(id, actionIndex);
      } else {
        this.events.dismissed(id);
      }
    }
  }

  /** @returns {NotificationPermission} */
  checkPermission() {
    const Ctor = getNotificationCtor();
    if (!Ctor) return PERM_NOT_DETERMINED;
    return mapPermission(Ctor.permission);
  }

  /** @returns {Promise<NotificationPermission>} */
  async requestPermission() {
    const Ctor = getNotificationCtor();
    if (!Ctor || typeof Ctor.requestPermission !== 'function') {
      throw this.rt.fail(this.rt.Unsupported, 'Notification API is unavailable');
    }
    try {
      const result = await Ctor.requestPermission();
      return mapPermission(result);
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.PermissionDenied);
    }
  }

  /** @param {NotificationRequest} request */
  scheduleOrShow(request) {
    const Ctor = getNotificationCtor();
    if (!Ctor) {
      throw this.rt.fail(this.rt.Unsupported, 'Notification API is unavailable');
    }
    if (mapPermission(Ctor.permission) === PERM_DENIED) {
      throw this.rt.fail(this.rt.PermissionDenied, 'Notification permission denied');
    }

    const existing = this.active.get(request.id);
    if (existing) {
      this.active.delete(request.id);
      try {
        existing.close();
      } catch {
        // Ignore close errors on already-dismissed browser notifications.
      }
    }

    const bodyText = request.subtitle
      ? (request.body ? `${request.subtitle}\n${request.body}` : request.subtitle)
      : request.body;

    /** @type {NotificationOptions} */
    const options = {
      body: bodyText,
      tag: request.tag ?? request.id,
      silent: Boolean(request.silent),
    };

    /** @type {Notification} */
    let notif;
    try {
      notif = new Ctor(request.title, options);
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.IoError);
    }

    this.active.set(request.id, notif);
    const id = request.id;

    notif.onclick = () => {
      if (this.active.get(id) === notif) {
        this.active.delete(id);
      }
      this.recordEvent(EVENT_CLICKED, id, null);
    };
    notif.onclose = () => {
      if (this.active.get(id) === notif) {
        this.active.delete(id);
      }
      this.recordEvent(EVENT_DISMISSED, id, null);
    };
  }

  /** @param {string} id */
  cancelNotification(id) {
    const existing = this.active.get(id);
    if (!existing) return;
    this.active.delete(id);
    try {
      existing.close();
    } catch {
      // Already closed by the browser.
    }
  }

  cancelAll() {
    for (const notif of this.active.values()) {
      try {
        notif.close();
      } catch {
        // Ignore close errors.
      }
    }
    this.active.clear();
  }

  dispose() {
    this.cancelAll();
    this.queue = [];
  }

  /** @returns {NotificationEventRecord[]} */
  pollEvents() {
    if (this.queue.length === 0) return [];
    const out = this.queue;
    this.queue = [];
    return out;
  }
}

/** @type {import('../ts/notifications_hybrid.generated.js').CreateNotificationsHost} */
export const createNotificationsHost = (events, rt) => new WebNotificationsHost(events, rt);
