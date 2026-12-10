// @ts-check
/**
 * Browser implementation of the `Notifications` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_notifications::export_notifications_web_host!` and type-checked against the
 * generated `HybridNotificationsHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 *
 * Delivery prefers the page's active Service Worker registration (`showNotification`: action
 * buttons, images, notifications that outlive the tab, and the only path Android Chrome allows)
 * and falls back to `new Notification(...)` without one. Clicks, dismissals, inbound pushes, and
 * subscription rotations from the worker (`service-worker.js`) arrive through `SwBridge`; Web Push
 * subscriptions go through `push.js`, and session-scoped triggers through `Scheduler`.
 *
 * Validation and control-character sanitization run in Rust (`NotificationsRules`) before requests
 * reach this host; policy caps from `NvNotificationsPolicy` are also checked at this boundary.
 */

import { NvNotificationsPolicy } from './nv_notifications_policy.generated.js';
import {
  PushTransport,
  decodeVapidKey,
  ensureRegistration,
  pushRegistrationOf,
  subscribe,
  subscriptionWire,
} from './push.js';
import {
  badgeApi,
  closeQuietly,
  closeWorkerNotifications,
  getNotificationCtor,
  isPageVisible,
  serviceWorkerContainer,
  showOptions,
} from './browser.js';
import { Scheduler, isDeferred } from './scheduler.js';
import { SwBridge } from './sw_bridge.js';

/** @typedef {import('../ts/notifications_hybrid.generated.js').HybridNotificationsHost} HybridNotificationsHost */
/** @typedef {import('../ts/notifications_hybrid.generated.js').ForegroundPresentation} ForegroundPresentation */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventRecord} NotificationEventRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationEventKind} NotificationEventKind */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationPermission} NotificationPermission */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationRequest} NotificationRequest */
/** @typedef {import('../ts/notifications_hybrid.generated.js').NotificationsCapabilities} NotificationsCapabilities */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PendingNotificationInfo} PendingNotificationInfo */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushRegisterConfig} PushRegisterConfig */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushRegistration} PushRegistration */
/** @typedef {import('../ts/notifications_hybrid.generated.js').PushMessageRecord} PushMessageRecord */
/** @typedef {import('../ts/notifications_hybrid.generated.js').HybridNotificationsEvents} HybridNotificationsEvents */
/** @typedef {import('./sw_bridge.js').SubscriptionWire} SubscriptionWire */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */
const PERM_NOT_DETERMINED = /** @type {NotificationPermission} */ (0);
const PERM_DENIED = /** @type {NotificationPermission} */ (1);
const PERM_GRANTED = /** @type {NotificationPermission} */ (2);

const EVENT_CLICKED = /** @type {NotificationEventKind} */ (1);
const EVENT_DISMISSED = /** @type {NotificationEventKind} */ (2);

/** @type {ForegroundPresentation} */
const PRESENT_ALL = Object.freeze({ showBanner: true, playSound: true, updateBadge: true, addToList: true });

const P = NvNotificationsPolicy;

/**
 * Chromium's `getNotifications()` permanently drops stored notifications that are not displayed
 * yet (the display is posted after `showNotification` stores them), so no read starts while a
 * show is in flight or within this window after one (`docs/UPSTREAM.md`).
 */
const SYNC_QUIET_MS = 2000;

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

/**
 * @param {PushRegistration | null} a
 * @param {PushRegistration} b
 */
function samePush(a, b) {
  return a !== null && a.token === b.token && a.webPushP256dh === b.webPushP256dh && a.webPushAuth === b.webPushAuth;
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
    this.disposed = false;
    /** Delivered ids: the page `Notification`, or `null` when the Service Worker showed it. */
    /** @type {Map<string, Notification | null>} */
    this.delivered = new Map();
    /** Worker notifications whose `showNotification` has not settled yet. */
    /** @type {Set<string>} */
    this.showing = new Set();
    /** No `getNotifications()` read before this time (see `SYNC_QUIET_MS`). */
    this.quietUntil = 0;
    /** Bumped by every local change to `delivered`, so an older `getNotifications()` result is dropped. */
    this.epoch = 0;
    /** @type {NotificationEventRecord[]} */
    this.queue = [];
    /** @type {PushMessageRecord[]} */
    this.pushQueue = [];
    /** @type {ForegroundPresentation} */
    this.presentation = PRESENT_ALL;
    /** @type {ServiceWorkerRegistration | null} */
    this.registration = null;
    /** @type {PushRegistration | null} */
    this.push = null;
    this.scheduler = new Scheduler((request) => this.fireScheduled(request), P.maxNotificationPendingList);
    const container = serviceWorkerContainer();
    /** @type {SwBridge | null} */
    this.bridge = null;
    if (container) {
      this.bridge = new SwBridge(
        {
          event: (record) => this.onWorkerEvent(record),
          push: (message) => this.onPushMessage(message),
          subscription: (sub) => this.onSubscription(sub),
        },
        container,
      );
      container.getRegistration().then((reg) => reg && this.adopt(reg), () => {});
      container.ready.then((reg) => this.adopt(reg), () => {});
    }
  }

  /**
   * Starts delivering through `reg` once it has an active worker: sends the foreground policy,
   * claims cold-launch clicks, syncs delivered ids, and restores an existing push subscription.
   * @param {ServiceWorkerRegistration} reg
   */
  adopt(reg) {
    if (this.disposed || !reg.active || this.registration === reg) return;
    this.registration = reg;
    this.bridge?.attach(reg, this.presentation);
    this.syncDelivered();
    reg.pushManager?.getSubscription().then(
      (sub) => sub && !this.disposed && this.onSubscription(subscriptionWire(sub)),
      () => {},
    );
  }

  /**
   * Refreshes the worker part of `delivered` from `getNotifications()`, unless a worker show may
   * still be settling (the cached ids are authoritative then).
   */
  syncDelivered() {
    if (this.showing.size > 0 || Date.now() < this.quietUntil) return;
    const epoch = this.epoch;
    this.registration?.getNotifications().then(
      (list) => {
        if (this.disposed || epoch !== this.epoch) return;
        const live = new Set(list.map((n) => String(n.data?.nvId ?? n.tag)));
        for (const [id, notif] of this.delivered) {
          if (notif === null && !live.has(id)) this.delivered.delete(id);
        }
        for (const id of live) if (!this.delivered.has(id)) this.delivered.set(id, null);
      },
      () => {},
    );
  }

  /**
   * Queues `record` (evicting the oldest entry on overflow) and pushes it to the bound events sink.
   * @param {NotificationEventRecord} record
   */
  recordEvent(record) {
    if (this.queue.length >= P.maxNotificationPendingEvents) this.queue.shift();
    this.queue.push(record);
    if (!this.events) return;
    if (record.kind === EVENT_DISMISSED) this.events.dismissed(record.id);
    else this.events.clicked(record);
  }

  /** @param {NotificationEventRecord} record */
  onWorkerEvent(record) {
    this.epoch += 1;
    if (this.delivered.get(record.id) === null) this.delivered.delete(record.id);
    this.recordEvent(record);
  }

  /** @param {PushMessageRecord} message */
  onPushMessage(message) {
    // The worker relays a push before showing it.
    this.quietUntil = Date.now() + SYNC_QUIET_MS;
    if (this.pushQueue.length >= P.maxNotificationPendingEvents) this.pushQueue.shift();
    this.pushQueue.push(message);
    this.events?.pushReceived(message);
  }

  /**
   * Caches a (rotated) subscription and emits `pushTokenChanged` when it differs; `null` clears.
   * @param {SubscriptionWire | null} sub
   */
  onSubscription(sub) {
    if (sub === null) {
      this.push = null;
      return;
    }
    const registration = pushRegistrationOf(sub);
    if (samePush(this.push, registration)) return;
    this.push = registration;
    this.events?.pushTokenChanged(registration);
  }

  /** Action buttons the active worker can render (Chrome reports `Notification.maxActions`). */
  workerMaxActions() {
    if (!this.registration?.active) return 0;
    const browserMax = /** @type {{ maxActions?: number } | null} */ (getNotificationCtor())?.maxActions;
    return Math.min(P.maxNotificationActions, browserMax ?? P.maxNotificationActions);
  }

  /** @returns {NotificationsCapabilities} */
  capabilities() {
    const worker = Boolean(this.registration?.active);
    const canNotify = worker || getNotificationCtor() !== null;
    const remotePush = 'PushManager' in globalThis && serviceWorkerContainer() !== undefined;
    const maxActions = this.workerMaxActions();
    return {
      supportsScheduling: canNotify,
      supportsRepeatingSchedule: canNotify,
      supportsActionButtons: maxActions > 0,
      supportsInlineReply: false,
      supportsChannels: false,
      supportsAttachments: worker,
      supportsAppBadge: badgeApi() !== null,
      supportsRemotePush: remotePush,
      supportsSilentPush: false,
      supportsForegroundPolicy: canNotify,
      supportsSandboxedPortal: false,
      maxActions,
      maxAttachments: worker ? 1 : 0,
      pushTransport: remotePush ? PushTransport.WebPush : PushTransport.None,
      reserved0: 0,
      reserved1: 0,
    };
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
        /** @param {(v: any) => void} fn */
        const once = (fn) => (/** @type {any} */ v) => {
          if (!settled) {
            settled = true;
            fn(v);
          }
        };
        try {
          // Safari only supports the legacy callback form; others return a Promise.
          const maybePromise = Ctor.requestPermission(/** @type {NotificationPermissionCallback} */ (once(resolve)));
          if (maybePromise && typeof maybePromise.then === 'function') maybePromise.then(once(resolve), once(reject));
        } catch (err) {
          once(reject)(err);
        }
      });
      return mapPermission(result);
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.PermissionDenied);
    }
  }

  /**
   * Re-checks the shared policy caps at the JS boundary.
   * @param {NotificationRequest} request
   */
  validate(request) {
    const len = this.rt.utf8ByteLen;
    const invalid = (/** @type {string} */ message) => this.rt.fail(this.rt.InvalidArg, message);
    if (!request.id || len(request.id) > P.maxNotificationIdBytes) throw invalid('Invalid notification id length');
    if (!request.title || len(request.title) > P.maxNotificationTitleBytes) throw invalid('Invalid notification title length');
    if (request.body && len(request.body) > P.maxNotificationBodyBytes) throw invalid('Invalid notification body length');
    if (request.subtitle && len(request.subtitle) > P.maxNotificationSubtitleBytes) {
      throw invalid('Invalid notification subtitle length');
    }
    if (request.tag && len(request.tag) > P.maxNotificationTagBytes) throw invalid('Invalid notification tag length');
    if (request.actions.length > P.maxNotificationActions) throw invalid('Too many notification actions');
    const actionIds = new Set();
    for (const action of request.actions) {
      if (!action.id || len(action.id) > P.maxNotificationActionIdBytes || actionIds.has(action.id)) {
        throw invalid('Invalid or duplicate notification action id');
      }
      actionIds.add(action.id);
      if (!action.label || len(action.label) > P.maxNotificationActionLabelBytes) {
        throw invalid('Invalid notification action label length');
      }
    }
  }

  /** @param {NotificationRequest} request */
  scheduleOrShow(request) {
    const Ctor = getNotificationCtor();
    if (!Ctor && !this.registration?.active) {
      throw this.rt.fail(this.rt.Unsupported, 'Notification API is unavailable');
    }
    this.validate(request);
    if (Ctor && mapPermission(Ctor.permission) === PERM_DENIED) {
      throw this.rt.fail(this.rt.PermissionDenied, 'Notification permission denied');
    }
    const { trigger } = request;
    if (isDeferred(trigger)) {
      if (!this.scheduler.schedule({ ...request, trigger })) {
        throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification trigger');
      }
      return;
    }
    this.scheduler.cancel(request.id);
    this.deliver(request);
  }

  /**
   * Delivers a due scheduled request; failures (permission revoked meanwhile) drop it silently
   * because no caller is waiting.
   * @param {NotificationRequest} request
   */
  fireScheduled(request) {
    if (this.checkPermission() === PERM_DENIED) return;
    try {
      this.deliver(request);
    } catch {
      // Nothing to report to: the scheduling call already returned.
    }
  }

  /**
   * Shows `request` now, honoring the foreground policy while the page is visible.
   * @param {NotificationRequest} request
   */
  deliver(request) {
    const visible = isPageVisible();
    const policy = this.presentation;
    if (request.badge !== null && (!visible || policy.updateBadge)) this.applyBadge(request.badge);
    // The web has no "list only" delivery: a notification is shown or not at all.
    if (visible && !policy.showBanner && !policy.addToList) return;
    const silent = request.silent || (visible && !policy.playSound);

    this.epoch += 1;
    const previous = this.delivered.get(request.id);
    if (previous) closeQuietly(previous);
    this.delivered.delete(request.id);

    const reg = this.registration;
    if (reg?.active) {
      this.showViaWorker(reg, request, silent);
      return;
    }
    const Ctor = getNotificationCtor();
    const container = serviceWorkerContainer();
    try {
      if (!Ctor) throw new TypeError('Notification API is unavailable');
      this.showInPage(Ctor, request, silent);
    } catch (err) {
      // Android Chrome forbids `new Notification()`; a controlled page reaches its worker instead.
      if (!container?.controller) {
        throw err instanceof TypeError
          ? this.rt.fail(this.rt.Unsupported, `Page notifications are unavailable here; register a Service Worker (${err.message})`)
          : this.rt.fromDomError(err, this.rt.IoError);
      }
      container.ready.then((r) => !this.disposed && this.showViaWorker(r, request, silent), () => {});
    }
  }

  /**
   * @param {ServiceWorkerRegistration} reg
   * @param {NotificationRequest} request
   * @param {boolean} silent
   */
  showViaWorker(reg, request, silent) {
    const { id } = request;
    const options = showOptions(request, silent);
    options.actions = request.actions.slice(0, this.workerMaxActions()).map((a) => ({ action: a.id, title: a.label }));
    this.epoch += 1;
    this.delivered.set(id, null);
    this.showing.add(id);
    const settled = () => {
      this.showing.delete(id);
      this.quietUntil = Date.now() + SYNC_QUIET_MS;
    };
    reg.showNotification(request.title, options).then(settled, () => {
      settled();
      if (this.delivered.get(id) === null) this.delivered.delete(id);
    });
  }

  /**
   * @param {typeof Notification} Ctor
   * @param {NotificationRequest} request
   * @param {boolean} silent
   */
  showInPage(Ctor, request, silent) {
    const notif = new Ctor(request.title, showOptions(request, silent));
    const { id } = request;
    this.delivered.set(id, notif);
    /** @param {NotificationEventKind} kind */
    const settle = (kind) => {
      if (this.delivered.get(id) === notif) this.delivered.delete(id);
      const clicked = kind === EVENT_CLICKED;
      this.recordEvent({
        kind,
        id,
        actionId: null,
        actionIndex: null,
        replyText: null,
        url: clicked ? request.url : null,
        data: clicked ? request.data : [],
        isRemote: false,
      });
    };
    notif.onclick = () => settle(EVENT_CLICKED);
    notif.onclose = () => settle(EVENT_DISMISSED);
    notif.onerror = () => {
      if (this.delivered.get(id) === notif) this.delivered.delete(id);
    };
  }

  /** @param {string} id */
  cancelNotification(id) {
    if (!id || this.rt.utf8ByteLen(id) > P.maxNotificationIdBytes) {
      throw this.rt.fail(this.rt.InvalidArg, 'Invalid notification id length');
    }
    this.scheduler.cancel(id);
    this.epoch += 1;
    const existing = this.delivered.get(id);
    this.delivered.delete(id);
    if (existing) closeQuietly(existing);
    else closeWorkerNotifications(this.registration, id);
  }

  cancelAll() {
    this.scheduler.clear();
    this.epoch += 1;
    for (const notif of this.delivered.values()) if (notif) closeQuietly(notif);
    this.delivered.clear();
    closeWorkerNotifications(this.registration);
  }

  /** @returns {PendingNotificationInfo[]} */
  listPending() {
    return this.scheduler.list();
  }

  /**
   * Delivered ids as last synced; each call also refreshes the worker part from the browser.
   * @returns {string[]}
   */
  listDelivered() {
    this.syncDelivered();
    return [...this.delivered.keys()];
  }

  upsertChannel() {
    throw this.rt.fail(this.rt.Unsupported, 'Notification channels are unavailable on Web');
  }

  deleteChannel() {
    throw this.rt.fail(this.rt.Unsupported, 'Notification channels are unavailable on Web');
  }

  /** @param {number} count */
  applyBadge(count) {
    const api = badgeApi();
    if (!api) return false;
    // Browsers reject badges outside an installed app; the request itself still succeeded.
    (count > 0 ? api.setAppBadge(count) : api.clearAppBadge()).catch(() => {});
    return true;
  }

  /** @param {number | null} count */
  setBadgeCount(count) {
    if (!this.applyBadge(count ?? 0)) {
      throw this.rt.fail(this.rt.Unsupported, 'Badging API (navigator.setAppBadge) is unavailable');
    }
  }

  /** @param {ForegroundPresentation} policy */
  setForegroundPresentation(policy) {
    this.presentation = Object.freeze({ ...policy });
    this.bridge?.sendPolicy(this.presentation);
  }

  /**
   * Subscribes to Web Push through the page's Service Worker (registering
   * `config.serviceWorkerPath` or the default drop-in worker when needed).
   * @param {PushRegisterConfig} config
   * @returns {Promise<PushRegistration>}
   */
  async registerPush(config) {
    const container = serviceWorkerContainer();
    if (!container || !('PushManager' in globalThis)) {
      throw this.rt.fail(this.rt.Unsupported, 'Web Push needs Service Worker and PushManager support in a secure context');
    }
    const key = config.vapidPublicKey === null ? null : decodeVapidKey(config.vapidPublicKey);
    if (!key) {
      throw this.rt.fail(this.rt.InvalidArg, 'Web Push needs a base64url VAPID public key (65-byte uncompressed P-256 point)');
    }
    let permission = this.checkPermission();
    if (permission === PERM_NOT_DETERMINED) permission = await this.requestPermission();
    if (permission !== PERM_GRANTED) {
      throw this.rt.fail(this.rt.PermissionDenied, 'Notification permission is required for Web Push');
    }
    try {
      const reg = await ensureRegistration(container, config.serviceWorkerPath);
      this.adopt(reg);
      this.onSubscription(subscriptionWire(await subscribe(reg, key)));
    } catch (err) {
      // `AbortError` here is the push service failing, not a user cancellation.
      const name = err instanceof Error || err instanceof DOMException ? err.name : '';
      throw name === 'AbortError'
        ? this.rt.fail(this.rt.IoError, `Push service error: ${/** @type {Error} */ (err).message}`)
        : this.rt.fromDomError(err, this.rt.IoError);
    }
    if (!this.push) throw this.rt.fail(this.rt.IoError, 'Push subscription vanished');
    return this.push;
  }

  /** @returns {Promise<void>} */
  async unregisterPush() {
    const container = serviceWorkerContainer();
    try {
      const reg = this.registration ?? (await container?.getRegistration());
      const sub = await reg?.pushManager?.getSubscription();
      if (sub) await sub.unsubscribe();
    } catch (err) {
      throw this.rt.fromDomError(err, this.rt.IoError);
    }
    this.push = null;
  }

  /** @returns {PushRegistration | null} */
  currentPushRegistration() {
    return this.push;
  }

  /** @returns {PushMessageRecord[]} */
  pollPushMessages() {
    const out = this.pushQueue;
    this.pushQueue = [];
    return out;
  }

  /**
   * Stops timers and in-page notifications (their handlers die with this host). Worker
   * notifications stay in the tray: they outlive the page by design.
   */
  dispose() {
    this.disposed = true;
    this.scheduler.clear();
    for (const notif of this.delivered.values()) if (notif) closeQuietly(notif);
    this.delivered.clear();
    this.bridge?.dispose();
    this.bridge = null;
    this.registration = null;
    this.queue = [];
    this.pushQueue = [];
    this.events = undefined;
  }

  /** @returns {NotificationEventRecord[]} */
  pollEvents() {
    const out = this.queue;
    this.queue = [];
    return out;
  }
}

/** @type {import('../ts/notifications_hybrid.generated.js').CreateNotificationsHost} */
export const createNotificationsHost = (events, rt) => new WebNotificationsHost(events, rt);
