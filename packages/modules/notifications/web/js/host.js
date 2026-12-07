// @ts-check
/**
 * Browser implementation of the `Notifications` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_notifications::export_notifications_web_host!` and type-checked against the
 * generated `HybridNotificationsHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 *
 * Validation and control-character sanitization run in Rust (`NotificationsRules`) before requests
 * reach this host; policy caps from `NvNotificationsPolicy` are also checked at this boundary.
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

const UTF8_ENCODER = typeof TextEncoder !== 'undefined' ? new TextEncoder() : null;

/**
 * Returns the UTF-8 byte length of `str`.
 * @param {string} str
 * @returns {number}
 */
function utf8ByteLength(str) {
  if (UTF8_ENCODER) return UTF8_ENCODER.encode(str).byteLength;
  let bytes = 0;
  for (let i = 0; i < str.length; i += 1) {
    const code = str.charCodeAt(i);
    if (code < 0x80) bytes += 1;
    else if (code < 0x800) bytes += 2;
    else if (code >= 0xd800 && code <= 0xdbff) {
      bytes += 4;
      i += 1;
    } else bytes += 3;
  }
  return bytes;
}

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

/**
 * Detaches all DOM event handlers before closing a browser `Notification` so programmatic
 * replacement, cancellation, or disposal never fires a spurious `dismissed` event.
 * @param {Notification} notif
 */
function closeQuietly(notif) {
  notif.onclick = null;
  notif.onclose = null;
  notif.onerror = null;
  try {
    notif.close();
  } catch {
    // Ignore close errors on already-dismissed browser notifications.
  }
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
    this.maxIdBytes = NvNotificationsPolicy.maxNotificationIdBytes;
    this.maxTitleBytes = NvNotificationsPolicy.maxNotificationTitleBytes;
    this.maxBodyBytes = NvNotificationsPolicy.maxNotificationBodyBytes;
    this.maxSubtitleBytes = NvNotificationsPolicy.maxNotificationSubtitleBytes;
    this.maxTagBytes = NvNotificationsPolicy.maxNotificationTagBytes;
    this.maxActionLabels = NvNotificationsPolicy.maxNotificationActionLabels;
    this.maxActionLabelBytes = NvNotificationsPolicy.maxNotificationActionLabelBytes;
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
      const result = await new Promise((resolve, reject) => {
        let settled = false;
        /** @param {string} value */
        const settle = (value) => {
          if (!settled) {
            settled = true;
            resolve(value);
          }
        };
        try {
          const maybePromise = Ctor.requestPermission(
            /** @type {NotificationPermissionCallback} */ ((value) => settle(value)),
          );
          if (maybePromise && typeof maybePromise.then === 'function') {
            maybePromise.then(settle, (err) => {
              if (!settled) {
                settled = true;
                reject(err);
              }
            });
          }
        } catch (err) {
          if (!settled) {
            settled = true;
            reject(err);
          }
        }
      });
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
    if (!request.id || utf8ByteLength(request.id) > this.maxIdBytes) {
      throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification id length');
    }
    if (!request.title || utf8ByteLength(request.title) > this.maxTitleBytes) {
      throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification title length');
    }
    if (request.body && utf8ByteLength(request.body) > this.maxBodyBytes) {
      throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification body length');
    }
    if (request.subtitle && utf8ByteLength(request.subtitle) > this.maxSubtitleBytes) {
      throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification subtitle length');
    }
    if (request.tag && utf8ByteLength(request.tag) > this.maxTagBytes) {
      throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification tag length');
    }
    if (request.actionLabels && request.actionLabels.length > this.maxActionLabels) {
      throw this.rt.fail(this.rt.InvalidArg, 'Too many notification action labels');
    }
    if (request.actionLabels) {
      for (const label of request.actionLabels) {
        if (!label || utf8ByteLength(label) > this.maxActionLabelBytes) {
          throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification action label length');
        }
      }
    }
    if (mapPermission(Ctor.permission) === PERM_DENIED) {
      throw this.rt.fail(this.rt.PermissionDenied, 'Notification permission denied');
    }

    const existing = this.active.get(request.id);
    if (existing) {
      this.active.delete(request.id);
      closeQuietly(existing);
    }

    const bodyText = request.subtitle
      ? (request.body ? `${request.subtitle}\n${request.body}` : request.subtitle)
      : request.body;

    /** @type {NotificationOptions} */
    const options = {
      body: bodyText,
      // Always bind browser `tag` to deterministic `request.id` so distinct notification IDs
      // sharing a logical grouping `request.tag` do not overwrite each other in the browser tray.
      tag: request.id,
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
    notif.onerror = () => {
      if (this.active.get(id) === notif) {
        this.active.delete(id);
      }
    };
  }

  /** @param {string} id */
  cancelNotification(id) {
    if (!id || utf8ByteLength(id) > this.maxIdBytes) {
      throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification id length');
    }
    const existing = this.active.get(id);
    if (!existing) return;
    this.active.delete(id);
    closeQuietly(existing);
  }

  cancelAll() {
    for (const notif of this.active.values()) {
      closeQuietly(notif);
    }
    this.active.clear();
  }

  dispose() {
    this.cancelAll();
    this.queue = [];
    this.events = undefined;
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
